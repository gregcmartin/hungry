use crate::collected::{Collected, name_similarity};
use crate::config::Location;
use crate::events::{Activity, ActivityKind, AgentEvent, Stats};
use crate::models::*;
use crate::ranking::{CandidateInput, FinalResult, Pricing, make_final_result, rank_options};
use crate::scraper::ScraperClient;
use rig::message::ToolName;
use rig::tool::{DynamicTool, ToolExecutionError, ToolOutput};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};

pub struct RunContext {
    pub collected: Mutex<Collected>,
    pub final_result: Mutex<Option<FinalResult>>,
    pub events: Mutex<std::sync::mpsc::Sender<AgentEvent>>,
    pub location: Location,
    pub category: String,
    pub pricing: Pricing,
    pub scraper: Arc<ScraperClient>,
}

impl RunContext {
    pub fn emit(&self, kind: ActivityKind, message: impl Into<String>) {
        let sender = lock(&self.events).clone();
        let _ = sender.send(AgentEvent::Activity(Activity {
            kind,
            message: message.into(),
        }));
    }

    pub fn emit_stats(&self) {
        let stats = {
            let collected = lock(&self.collected);
            let (restaurants, items, reviews, price_checks) = collected.counts();
            Stats {
                restaurants,
                items,
                reviews,
                price_checks,
            }
        };
        let sender = lock(&self.events).clone();
        let _ = sender.send(AgentEvent::Stats(stats));
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn parse_failure(
    ctx: &RunContext,
    what: &str,
    error: impl std::fmt::Display,
) -> ToolExecutionError {
    let message = format!("Failed to parse {what} response from the scraper: {error}");
    ctx.emit(ActivityKind::Error, message.clone());
    ToolExecutionError::other(message)
}

fn tool_failure(ctx: &RunContext, what: &str, error: impl std::fmt::Display) -> ToolExecutionError {
    let message = format!("{what} failed: {error:#}");
    ctx.emit(ActivityKind::Error, message.clone());
    ToolExecutionError::other(format!(
        "{message}. You can retry once or continue with the other tools."
    ))
}

fn dynamic_tool<A, F, Fut>(name: &'static str, description: &'static str, handler: F) -> DynamicTool
where
    A: serde::de::DeserializeOwned + JsonSchema + 'static,
    F: Fn(A) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<ToolOutput, ToolExecutionError>> + Send + 'static,
{
    let parameters = serde_json::to_value(schemars::schema_for!(A))
        .unwrap_or_else(|_| json!({"type": "object"}));
    let tool_name = ToolName::new(name).expect("static tool name must be valid");
    DynamicTool::new(tool_name, description, parameters, move |args| {
        let future: rig::wasm_compat::WasmBoxedFuture<
            'static,
            Result<ToolOutput, ToolExecutionError>,
        > = match serde_json::from_value::<A>(args) {
            Ok(parsed) => Box::pin(handler(parsed)),
            Err(error) => Box::pin(async move {
                Err(ToolExecutionError::invalid_args(format!(
                    "invalid arguments: {error}"
                )))
            }),
        };
        future
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
struct SearchArgs {
    /// Food type or cuisine to search for, e.g. "Pizza", "Burgers", "Sushi".
    query: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct MenuArgs {
    /// Restaurant name exactly as returned by search_uber_eats.
    restaurant: String,
    /// Restaurant URL exactly as returned by search_uber_eats.
    url: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ReviewsArgs {
    /// Restaurant name exactly as returned by search_uber_eats.
    restaurant: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct PriceCheckArgs {
    /// Restaurant name exactly as returned by search_uber_eats.
    restaurant: String,
    /// Dish name exactly as returned by get_menu_items.
    dish: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct SubmitArgs {
    /// Exactly 10 distinct options, ordered best-first. Include each option's review synthesis and why it made the cut.
    options: Vec<CandidateInput>,
}

fn search_tool(ctx: Arc<RunContext>) -> DynamicTool {
    dynamic_tool::<SearchArgs, _, _>(
        "search_uber_eats",
        "Search Uber Eats for restaurants advertising delivery of a food type to the user's delivery address. Returns up to 12 restaurants with name, url, rating, review_count, delivery_fee, eta_minutes, promo, price bucket, and categories. Call this first.",
        move |args| {
            let ctx = ctx.clone();
            async move {
                let query = args.query.trim().to_string();
                if query.is_empty() {
                    return Err(ToolExecutionError::invalid_args(
                        "query must not be empty; pass the food type being researched",
                    ));
                }
                ctx.emit(
                    ActivityKind::Search,
                    format!(
                        "Searching Uber Eats for \"{}\" near {} ({})",
                        query, ctx.location.label, ctx.location.address
                    ),
                );
                let params = json!({
                    "query": query,
                    "location": ctx.location.address,
                    "lat": ctx.location.lat,
                    "lng": ctx.location.lng,
                    "category": ctx.category,
                });
                let value = ctx
                    .scraper
                    .call("uber_eats_search", params)
                    .await
                    .map_err(|error| tool_failure(&ctx, "Uber Eats search", error))?;
                let response: UberEatsSearchResponse = serde_json::from_value(value)
                    .map_err(|error| parse_failure(&ctx, "Uber Eats search", error))?;
                let count = response.restaurants.len();
                {
                    let mut collected = lock(&ctx.collected);
                    collected.add_restaurants(response.restaurants.clone());
                }
                ctx.emit_stats();
                if let Some(note) = response.note.as_deref().filter(|n| !n.trim().is_empty()) {
                    ctx.emit(ActivityKind::Info, note.to_string());
                }
                if count == 0 {
                    ctx.emit(
                        ActivityKind::Error,
                        "Uber Eats search returned no restaurants.",
                    );
                } else {
                    ctx.emit(
                        ActivityKind::Success,
                        format!("Found {count} restaurants advertising \"{query}\""),
                    );
                }
                let restaurants: Vec<Value> = response
                    .restaurants
                    .iter()
                    .take(12)
                    .map(|r| {
                        json!({
                            "name": r.name,
                            "url": r.url,
                            "rating": r.rating,
                            "review_count": r.review_count,
                            "delivery_fee": r.delivery_fee,
                            "eta_minutes": r.eta_minutes,
                            "promo": r.promo,
                            "price_bucket": r.price_bucket,
                            "categories": r.categories,
                        })
                    })
                    .collect();
                Ok(ToolOutput::json(json!({
                    "count": count,
                    "restaurants": restaurants,
                    "note": response.note,
                })))
            }
        },
    )
}

fn menu_tool(ctx: Arc<RunContext>) -> DynamicTool {
    dynamic_tool::<MenuArgs, _, _>(
        "get_menu_items",
        "Fetch the Uber Eats menu for one restaurant: item names, descriptions, ratings, and the advertised Uber Eats prices. Call this for at least 8 restaurants from search_uber_eats so there are plenty of dishes to rank.",
        move |args| {
            let ctx = ctx.clone();
            async move {
                let restaurant = args.restaurant.trim().to_string();
                let url = args.url.trim().to_string();
                if restaurant.is_empty() || url.is_empty() {
                    return Err(ToolExecutionError::invalid_args(
                        "restaurant and url are both required (use values from search_uber_eats)",
                    ));
                }
                let cached = {
                    let collected = lock(&ctx.collected);
                    collected.has_menu_for(&url)
                };
                if let Some(items) = cached {
                    let count = items.len();
                    ctx.emit(
                        ActivityKind::Info,
                        format!("Using cached menu for {restaurant} ({count} priced items)"),
                    );
                    return Ok(ToolOutput::json(json!({
                        "restaurant": restaurant,
                        "items": menu_payload(&items),
                        "note": "Returned from the session's already-collected menu data.",
                    })));
                }
                ctx.emit(
                    ActivityKind::Menu,
                    format!("Pulling the Uber Eats menu for {restaurant}"),
                );
                let params = json!({
                    "url": url,
                    "restaurant": restaurant,
                    "location": ctx.location.address,
                    "lat": ctx.location.lat,
                    "lng": ctx.location.lng,
                    "category": ctx.category,
                });
                let value = ctx
                    .scraper
                    .call("uber_eats_menu", params)
                    .await
                    .map_err(|error| tool_failure(&ctx, "Uber Eats menu fetch", error))?;
                let response: UberEatsMenuResponse = serde_json::from_value(value)
                    .map_err(|error| parse_failure(&ctx, "Uber Eats menu", error))?;
                let incoming = response.items.len();
                let added = {
                    let mut collected = lock(&ctx.collected);
                    collected.add_menu(&restaurant, &url, response.items.clone())
                };
                ctx.emit_stats();
                if let Some(note) = response.note.as_deref().filter(|n| !n.trim().is_empty()) {
                    ctx.emit(ActivityKind::Info, note.to_string());
                }
                let stored = {
                    let collected = lock(&ctx.collected);
                    collected
                        .menus
                        .iter()
                        .filter(|item| item.restaurant_url == url || item.restaurant == restaurant)
                        .cloned()
                        .collect::<Vec<_>>()
                };
                if added == 0 && incoming == 0 {
                    ctx.emit(
                        ActivityKind::Error,
                        format!("No menu items parsed for {restaurant} ({url})"),
                    );
                } else {
                    ctx.emit(
                        ActivityKind::Success,
                        format!(
                            "Scanned {restaurant}: {incoming} item(s) returned, {added} new priced item(s) collected"
                        ),
                    );
                }
                Ok(ToolOutput::json(json!({
                    "restaurant": restaurant,
                    "items": menu_payload(&stored),
                    "note": response.note,
                })))
            }
        },
    )
}

fn menu_payload(items: &[MenuItem]) -> Vec<Value> {
    items
        .iter()
        .filter(|item| item.price > 0.0)
        .take(70)
        .map(|item| {
            json!({
                "item_id": item.item_id,
                "name": item.name,
                "description": item
                    .description
                    .as_deref()
                    .map(|d| truncate(d, 150)),
                "advertised_price": item.price,
                "rating": item.rating,
                "section": item.section,
            })
        })
        .collect()
}

fn reviews_tool(ctx: Arc<RunContext>) -> DynamicTool {
    dynamic_tool::<ReviewsArgs, _, _>(
        "research_reviews",
        "Research Yelp and Reddit reviews for one restaurant: Yelp rating, review count, price bucket, top Yelp review snippets, and Reddit posts/comments. Returns review text only — you judge the quality (0-10) and summarize it.",
        move |args| {
            let ctx = ctx.clone();
            async move {
                let restaurant = args.restaurant.trim().to_string();
                if restaurant.is_empty() {
                    return Err(ToolExecutionError::invalid_args(
                        "restaurant must not be empty",
                    ));
                }
                let cached = {
                    let collected = lock(&ctx.collected);
                    collected.best_review(&restaurant).cloned()
                };
                if let Some(digest) = cached {
                    let has_data = digest.yelp_rating.is_some()
                        || !digest.yelp_reviews.is_empty()
                        || !digest.reddit_posts.is_empty();
                    if has_data {
                        ctx.emit(
                            ActivityKind::Info,
                            format!("Using cached reviews for {restaurant}"),
                        );
                        return Ok(ToolOutput::json(review_payload(&digest)));
                    }
                }
                ctx.emit(
                    ActivityKind::Reviews,
                    format!("Researching Yelp + Reddit reviews for {restaurant}"),
                );
                let params = json!({
                    "restaurant": restaurant,
                    "location": ctx.location.address,
                    "lat": ctx.location.lat,
                    "lng": ctx.location.lng,
                    "category": ctx.category,
                });
                let value = ctx
                    .scraper
                    .call("reviews", params)
                    .await
                    .map_err(|error| tool_failure(&ctx, "Review research", error))?;
                let mut digest: ReviewDigest = serde_json::from_value(value)
                    .map_err(|error| parse_failure(&ctx, "reviews", error))?;
                digest.restaurant = restaurant.clone();
                for review in digest.yelp_reviews.iter_mut() {
                    if review.source.trim().is_empty() {
                        review.source = "yelp".to_string();
                    }
                    if review.url.is_none() {
                        review.url = digest.yelp_url.clone();
                    }
                }
                for post in digest.reddit_posts.iter_mut() {
                    if post.source.trim().is_empty() {
                        post.source = "reddit".to_string();
                    }
                }
                let yelp_count = digest.yelp_reviews.len();
                let reddit_count = digest.reddit_posts.len();
                let yelp_rating = digest.yelp_rating;
                let yelp_reviews_total = digest.yelp_review_count;
                {
                    let mut collected = lock(&ctx.collected);
                    collected.add_review(digest.clone());
                }
                ctx.emit_stats();
                if let Some(note) = digest.note.as_deref().filter(|n| !n.trim().is_empty()) {
                    ctx.emit(ActivityKind::Info, note.to_string());
                }
                if yelp_rating.is_none() && yelp_count == 0 && reddit_count == 0 {
                    ctx.emit(
                        ActivityKind::Error,
                        format!("No review data found for {restaurant}"),
                    );
                } else {
                    let rating_text = yelp_rating
                        .map(|r| format!("Yelp {r:.1}★"))
                        .unwrap_or_else(|| "Yelp rating n/a".to_string());
                    let total_text = yelp_reviews_total
                        .map(|n| format!(" ({n} reviews)"))
                        .unwrap_or_default();
                    ctx.emit(
                        ActivityKind::Success,
                        format!(
                            "{restaurant}: {rating_text}{total_text}, {yelp_count} Yelp snippet(s), {reddit_count} Reddit snippet(s)"
                        ),
                    );
                }
                Ok(ToolOutput::json(review_payload(&digest)))
            }
        },
    )
}

fn review_payload(digest: &ReviewDigest) -> Value {
    let yelp_reviews: Vec<Value> = digest
        .yelp_reviews
        .iter()
        .take(4)
        .map(|review| {
            json!({
                "text": truncate(&review.text, 420),
                "rating": review.score,
                "author": review.author,
            })
        })
        .collect();
    let reddit_posts: Vec<Value> = digest
        .reddit_posts
        .iter()
        .take(8)
        .map(|post| {
            json!({
                "source": post.source,
                "text": truncate(&post.text, 420),
                "score": post.score,
                "url": post.url,
            })
        })
        .collect();
    json!({
        "restaurant": digest.restaurant,
        "yelp_rating": digest.yelp_rating,
        "yelp_review_count": digest.yelp_review_count,
        "yelp_price": digest.yelp_price,
        "yelp_url": digest.yelp_url,
        "yelp_reviews": yelp_reviews,
        "reddit_posts": reddit_posts,
        "note": digest.note,
    })
}

fn price_tool(ctx: Arc<RunContext>) -> DynamicTool {
    dynamic_tool::<PriceCheckArgs, _, _>(
        "check_actual_price",
        "Check the restaurant's own listed price for a dish against the advertised Uber Eats price. Searches the web for the restaurant's official menu, fetches a non-aggregator page, and returns the price guess plus evidence snippets. Call this for the strongest candidate dishes (at least 6-10) so you can flag app markups.",
        move |args| {
            let ctx = ctx.clone();
            async move {
                let restaurant = args.restaurant.trim().to_string();
                let dish = args.dish.trim().to_string();
                if restaurant.is_empty() || dish.is_empty() {
                    return Err(ToolExecutionError::invalid_args(
                        "restaurant and dish are both required",
                    ));
                }
                let cached = {
                    let collected = lock(&ctx.collected);
                    collected
                        .price_checks
                        .iter()
                        .find(|check| {
                            name_similarity(&check.restaurant, &restaurant) > 0.8
                                && name_similarity(&check.dish, &dish) > 0.6
                        })
                        .cloned()
                };
                if let Some(mut check) = cached {
                    check.restaurant = restaurant.clone();
                    check.dish = dish.clone();
                    ctx.emit(
                        ActivityKind::Info,
                        format!("Using cached menu price check for {restaurant} / {dish}"),
                    );
                    return Ok(ToolOutput::json(price_payload(&check)));
                }
                ctx.emit(
                    ActivityKind::Price,
                    format!("Checking {restaurant}'s own menu price for \"{dish}\" (vs Uber Eats)"),
                );
                let params = json!({
                    "restaurant": restaurant,
                    "dish": dish,
                    "location": ctx.location.address,
                    "lat": ctx.location.lat,
                    "lng": ctx.location.lng,
                    "category": ctx.category,
                });
                let value = ctx
                    .scraper
                    .call("actual_price", params)
                    .await
                    .map_err(|error| tool_failure(&ctx, "Actual price check", error))?;
                let mut check: ActualPriceResult = serde_json::from_value(value)
                    .map_err(|error| parse_failure(&ctx, "actual price", error))?;
                check.restaurant = restaurant.clone();
                check.dish = dish.clone();
                let guess = check.actual_price_guess;
                let mentions = check.price_mentions.len();
                {
                    let mut collected = lock(&ctx.collected);
                    collected.add_price_check(check.clone());
                }
                ctx.emit_stats();
                if let Some(note) = check.note.as_deref().filter(|n| !n.trim().is_empty()) {
                    ctx.emit(ActivityKind::Info, note.to_string());
                }
                if let Some(price) = guess {
                    let source = check
                        .source_title
                        .clone()
                        .or_else(|| check.source_url.clone())
                        .unwrap_or_else(|| "restaurant page".to_string());
                    ctx.emit(
                        ActivityKind::Success,
                        format!(
                            "Official menu: {dish} at {restaurant} listed ${price:.2} ({source}; {mentions} evidence snippet(s))"
                        ),
                    );
                } else {
                    ctx.emit(
                        ActivityKind::Info,
                        format!("Could not verify {restaurant}'s own listed price for {dish}; pass actual_price=null for this dish."),
                    );
                }
                Ok(ToolOutput::json(price_payload(&check)))
            }
        },
    )
}

fn price_payload(check: &ActualPriceResult) -> Value {
    json!({
        "restaurant": check.restaurant,
        "dish": check.dish,
        "actual_price_guess": check.actual_price_guess,
        "source_url": check.source_url,
        "source_title": check.source_title,
        "price_mentions": check.price_mentions.iter().take(5).map(|m| json!({
            "price": m.price,
            "snippet": truncate(&m.snippet, 260),
        })).collect::<Vec<_>>(),
        "note": check.note,
    })
}

fn submit_tool(ctx: Arc<RunContext>) -> DynamicTool {
    dynamic_tool::<SubmitArgs, _, _>(
        "submit_ranked_options",
        "Submit your final ranking of exactly 10 distinct dishes. The deterministic ranker looks up scraped prices/ratings/reviews, computes quality score (0-10), adds delivery fee + tax + service fee + a fixed $1.00 driver tip, ranks by quality per delivered dollar, auto-fills any gaps from collected menus, and locks in the Top 10. Call this ONCE after your research; then reply DONE.",
        move |args| {
            let ctx = ctx.clone();
            async move {
                if args.options.is_empty() {
                    return Err(ToolExecutionError::invalid_args(
                        "options must not be empty; pass 10 ranked dishes after researching menus and reviews",
                    ));
                }
                ctx.emit(
                    ActivityKind::Rank,
                    format!(
                        "Ranking {} submitted option(s) by quality-to-value",
                        args.options.len()
                    ),
                );
                let outcome = {
                    let collected = lock(&ctx.collected);
                    rank_options(&args.options, &collected, ctx.pricing)
                };
                let auto_filled = outcome
                    .warnings
                    .iter()
                    .any(|warning| warning.starts_with("Auto-filled"));
                if outcome.options.is_empty() {
                    ctx.emit(
                        ActivityKind::Error,
                        "No submitted option could be matched to scraped Uber Eats prices.",
                    );
                    return Err(ToolExecutionError::other(
                        "None of the submitted options matched scraped menu prices. Call search_uber_eats and get_menu_items first, then submit restaurant + dish names exactly as returned.",
                    ));
                }
                let result = make_final_result(
                    &ctx.category,
                    &ctx.location.label,
                    &ctx.location.address,
                    outcome,
                    false,
                );
                let payload = json!({
                    "ranked_count": result.options.len(),
                    "auto_filled": auto_filled,
                    "summary": result.summary,
                    "warnings": result.warnings,
                    "top10": result.options.iter().map(|o| json!({
                        "rank": o.rank,
                        "restaurant": o.restaurant,
                        "dish": o.dish,
                        "quality_score": o.quality_score,
                        "total_delivered": o.total,
                        "quality_per_dollar": o.quality_per_dollar,
                        "price_markup_pct": o.price_markup_pct,
                    })).collect::<Vec<_>>(),
                });
                let top_message = match result.options.first() {
                    Some(top) => format!(
                        "Final Top {} locked. #1: {} — {} at ${:.2} delivered ({:.3} Q/$)",
                        result.options.len(),
                        top.restaurant,
                        top.dish,
                        top.total,
                        top.quality_per_dollar
                    ),
                    None => "Final ranking locked.".to_string(),
                };
                *lock(&ctx.final_result) = Some(result);
                ctx.emit(ActivityKind::Success, top_message);
                ctx.emit_stats();
                Ok(ToolOutput::json(payload))
            }
        },
    )
}

pub fn build_tools(ctx: Arc<RunContext>) -> Vec<DynamicTool> {
    vec![
        search_tool(ctx.clone()),
        menu_tool(ctx.clone()),
        reviews_tool(ctx.clone()),
        price_tool(ctx.clone()),
        submit_tool(ctx),
    ]
}

fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}
