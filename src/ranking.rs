use crate::collected::{Collected, normalize_text};
use crate::models::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// The driver tip is always exactly $1.00, per the app's rules.
pub const DRIVER_TIP: f64 = 1.0;
pub const TARGET_OPTIONS: usize = 10;

#[derive(Debug, Clone, Copy)]
pub struct Pricing {
    pub tax_pct: f64,
    pub service_fee_pct: f64,
    pub default_delivery_fee: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceBreakdown {
    pub advertised_price: f64,
    pub delivery_fee: f64,
    pub tax: f64,
    pub service_fee: f64,
    pub tip: f64,
    pub total: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CandidateInput {
    /// Restaurant name as returned by the Uber Eats search tool.
    pub restaurant: String,
    /// Dish name as returned by the menu tool.
    pub dish: String,
    /// Your honest 0-10 quality signal from Yelp + Reddit reviews (8-10 raved about, 6-7 positive, 5 mixed or no data, 3-4 complaints, 0-2 avoid).
    #[serde(default)]
    pub reddit_quality: Option<f64>,
    /// Two-sentence synthesis of what diners say about this dish/restaurant.
    #[serde(default)]
    pub review_summary: Option<String>,
    /// Why this option earns its place in the top 10 (value, quality, deal).
    #[serde(default)]
    pub why: Option<String>,
    /// Restaurant's own listed price if you verified it; null if not verified.
    #[serde(default)]
    pub actual_price: Option<f64>,
    /// URL where the restaurant's own price was listed.
    #[serde(default)]
    pub actual_price_source: Option<String>,
    /// Fallback Uber Eats price if the dish could not be matched to scraped menu data.
    #[serde(default)]
    pub advertised_price: Option<f64>,
    #[serde(default)]
    pub restaurant_url: Option<String>,
    #[serde(default)]
    pub yelp_rating: Option<f64>,
    #[serde(default)]
    pub yelp_reviews: Option<u32>,
    #[serde(default)]
    pub platform_rating: Option<f64>,
    #[serde(default)]
    pub delivery_fee: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankedOption {
    pub rank: usize,
    pub restaurant: String,
    pub restaurant_url: String,
    pub dish: String,
    pub description: Option<String>,
    pub item_id: Option<String>,
    pub quality_score: f64,
    pub value_index: f64,
    pub yelp_rating: Option<f64>,
    pub yelp_review_count: Option<u32>,
    pub platform_rating: Option<f64>,
    pub reddit_quality: Option<f64>,
    pub review_summary: String,
    pub why: String,
    pub deal_notes: Vec<String>,
    pub advertised_price: f64,
    pub actual_price: Option<f64>,
    pub actual_price_source: Option<String>,
    pub price_markup_pct: Option<f64>,
    pub delivery_fee: f64,
    pub tax: f64,
    pub service_fee: f64,
    pub tip: f64,
    pub total: f64,
    pub quality_per_dollar: f64,
}

#[derive(Debug, Clone, Default)]
pub struct RankOutcome {
    pub options: Vec<RankedOption>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FinalResult {
    pub category: String,
    pub location_label: String,
    pub location_address: String,
    pub options: Vec<RankedOption>,
    pub summary: String,
    pub warnings: Vec<String>,
}

pub fn make_final_result(
    category: &str,
    location_label: &str,
    location_address: &str,
    mut outcome: RankOutcome,
    auto_fallback: bool,
) -> FinalResult {
    let count = outcome.options.len();
    let summary = if let Some(top) = outcome.options.first() {
        let prefix = if auto_fallback {
            "Deterministic fallback ranking (the agent did not submit its own picks)."
        } else {
            "Agent-ranked."
        };
        format!(
            "{prefix} {count} options ranked by quality-to-value (quality 0-10 ÷ delivered total, $1.00 driver tip included). \
             Top pick: {} — {} at ${:.2} delivered (quality {:.1}/10, {:.3} Q/$).",
            top.restaurant, top.dish, top.total, top.quality_score, top.quality_per_dollar
        )
    } else {
        format!("No ranked options were produced ({count} available).")
    };
    if auto_fallback {
        outcome
            .warnings
            .push("Agent did not call submit_ranked_options; collected data was ranked deterministically.".to_string());
    }
    FinalResult {
        category: category.to_string(),
        location_label: location_label.to_string(),
        location_address: location_address.to_string(),
        options: outcome.options,
        summary,
        warnings: outcome.warnings,
    }
}

pub fn round_money(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

pub fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

pub fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// Quality score 0-10 from Yelp rating, LLM-judged Reddit/Yelp sentiment, and
/// the platform rating. Missing signals are dropped and weights renormalized.
pub fn compute_quality(
    yelp_rating: Option<f64>,
    reddit_quality: Option<f64>,
    platform_rating: Option<f64>,
) -> f64 {
    let components: [(Option<f64>, f64); 3] = [
        (yelp_rating.map(|r| r / 5.0 * 10.0), 0.45),
        (reddit_quality.map(|q| q.clamp(0.0, 10.0)), 0.30),
        (platform_rating.map(|r| r / 5.0 * 10.0), 0.25),
    ];
    let mut weighted = 0.0;
    let mut weight_sum = 0.0;
    for (value, weight) in components {
        if let Some(value) = value.filter(|v| v.is_finite()) {
            weighted += value.clamp(0.0, 10.0) * weight;
            weight_sum += weight;
        }
    }
    if weight_sum <= 0.0 {
        5.0
    } else {
        round1(weighted / weight_sum)
    }
}

pub fn price_breakdown(
    advertised_price: f64,
    delivery_fee: Option<f64>,
    pricing: Pricing,
) -> PriceBreakdown {
    let advertised_price = round_money(advertised_price.max(0.0));
    let delivery_fee = round_money(
        delivery_fee
            .unwrap_or(pricing.default_delivery_fee)
            .max(0.0),
    );
    let tax = round_money(advertised_price * pricing.tax_pct.max(0.0) / 100.0);
    let service_fee = round_money(advertised_price * pricing.service_fee_pct.max(0.0) / 100.0);
    let tip = DRIVER_TIP;
    let total = round_money(advertised_price + delivery_fee + tax + service_fee + tip);
    PriceBreakdown {
        advertised_price,
        delivery_fee,
        tax,
        service_fee,
        tip,
        total,
    }
}

fn build_deal_notes(
    advertised: f64,
    actual: Option<f64>,
    markup_pct: Option<f64>,
    promo: Option<&str>,
) -> Vec<String> {
    let mut notes = Vec::new();
    match (actual, markup_pct) {
        (Some(actual), Some(markup)) if markup > 5.0 => notes.push(format!(
            "Uber Eats ${advertised:.2} vs ${actual:.2} at the restaurant (+{markup:.0}% markup)"
        )),
        (Some(actual), Some(markup)) if markup < -5.0 => notes.push(format!(
            "Uber Eats ${advertised:.2} is {:.0}% below the restaurant's ${actual:.2}",
            -markup
        )),
        (Some(actual), Some(_)) => notes.push(format!(
            "Price matches the restaurant's listed ${actual:.2}"
        )),
        _ => notes.push("Restaurant's own listed price not verified".to_string()),
    }
    if let Some(promo) = promo.map(str::trim).filter(|p| !p.is_empty()) {
        notes.push(format!("Promo: {promo}"));
    }
    notes
}

struct RawCandidate<'a> {
    restaurant: String,
    restaurant_url: String,
    dish: String,
    description: Option<String>,
    item_id: Option<String>,
    advertised_price: f64,
    delivery_fee: Option<f64>,
    platform_rating: Option<f64>,
    yelp_rating: Option<f64>,
    yelp_review_count: Option<u32>,
    reddit_quality: Option<f64>,
    review_summary: String,
    why: String,
    actual_price: Option<f64>,
    actual_price_source: Option<String>,
    promo: Option<&'a str>,
}

fn assemble(raw: RawCandidate<'_>, pricing: &Pricing) -> RankedOption {
    let quality_score = compute_quality(raw.yelp_rating, raw.reddit_quality, raw.platform_rating);
    let breakdown = price_breakdown(raw.advertised_price, raw.delivery_fee, *pricing);
    let actual_price = raw.actual_price.filter(|p| *p > 0.0);
    let price_markup_pct =
        actual_price.map(|actual| round1((breakdown.advertised_price - actual) / actual * 100.0));
    let quality_per_dollar = round3(quality_score / breakdown.total.max(0.01));
    let deal_notes = build_deal_notes(
        breakdown.advertised_price,
        actual_price,
        price_markup_pct,
        raw.promo,
    );
    RankedOption {
        rank: 0,
        restaurant: raw.restaurant,
        restaurant_url: raw.restaurant_url,
        dish: raw.dish,
        description: raw.description,
        item_id: raw.item_id,
        quality_score,
        value_index: 0.0,
        yelp_rating: raw.yelp_rating,
        yelp_review_count: raw.yelp_review_count,
        platform_rating: raw.platform_rating,
        reddit_quality: raw.reddit_quality,
        review_summary: raw.review_summary,
        why: raw.why,
        deal_notes,
        advertised_price: breakdown.advertised_price,
        actual_price,
        actual_price_source: raw.actual_price_source,
        price_markup_pct,
        delivery_fee: breakdown.delivery_fee,
        tax: breakdown.tax,
        service_fee: breakdown.service_fee,
        tip: breakdown.tip,
        total: breakdown.total,
        quality_per_dollar,
    }
}

fn resolve_input(
    input: &CandidateInput,
    collected: &Collected,
    pricing: &Pricing,
) -> Result<RankedOption, String> {
    let restaurant = collected.best_restaurant(&input.restaurant);
    let item = collected.best_item(&input.restaurant, &input.dish);
    let advertised_price = item
        .map(|i| i.price)
        .or(input.advertised_price)
        .filter(|price| price.is_finite() && *price > 0.0)
        .ok_or_else(|| {
            format!(
                "no valid Uber Eats price for '{}' at '{}'",
                input.dish, input.restaurant
            )
        })?;

    let restaurant_name = restaurant
        .map(|r| r.name.clone())
        .or_else(|| item.map(|i| i.restaurant.clone()))
        .unwrap_or_else(|| input.restaurant.clone());
    let restaurant_url = restaurant
        .map(|r| r.url.clone())
        .filter(|url| !url.is_empty())
        .or_else(|| {
            item.map(|i| i.restaurant_url.clone())
                .filter(|url| !url.is_empty())
        })
        .or_else(|| input.restaurant_url.clone())
        .unwrap_or_default();
    let review = collected.best_review(&restaurant_name);
    let delivery_fee = restaurant
        .and_then(|r| r.delivery_fee)
        .or(input.delivery_fee);
    let platform_rating = restaurant
        .and_then(|r| r.rating)
        .or(input.platform_rating)
        .or_else(|| item.and_then(|i| i.rating));
    let yelp_rating = review.and_then(|r| r.yelp_rating).or(input.yelp_rating);
    let yelp_review_count = review
        .and_then(|r| r.yelp_review_count)
        .or(input.yelp_reviews);
    let promo = restaurant.and_then(|r| r.promo.as_deref());

    let (actual_price, actual_price_source) = match input.actual_price {
        Some(price) if price.is_finite() && price > 0.0 => {
            (Some(price), input.actual_price_source.clone())
        }
        _ => {
            let guess = collected.price_guess(&restaurant_name, &input.dish);
            match guess {
                Some((price, source)) => {
                    let source = input.actual_price_source.clone().or(source);
                    (Some(price), source)
                }
                None => (None, None),
            }
        }
    };

    let review_summary = input
        .review_summary
        .clone()
        .filter(|summary| !summary.trim().is_empty())
        .unwrap_or_else(|| "No review synthesis available for this dish.".to_string());
    let why = input
        .why
        .clone()
        .filter(|text| !text.trim().is_empty())
        .unwrap_or_else(|| "Ranked by the deterministic quality-to-value formula.".to_string());

    let mut actual_price_source = actual_price.and(actual_price_source);
    if actual_price.is_none() {
        actual_price_source = None;
    }

    let raw = RawCandidate {
        restaurant: restaurant_name,
        restaurant_url,
        dish: item
            .map(|i| i.name.clone())
            .unwrap_or_else(|| input.dish.clone()),
        description: item.and_then(|i| i.description.clone()),
        item_id: item.and_then(|i| i.item_id.clone()),
        advertised_price,
        delivery_fee,
        platform_rating,
        yelp_rating,
        yelp_review_count,
        reddit_quality: input.reddit_quality,
        review_summary,
        why,
        actual_price,
        actual_price_source,
        promo,
    };
    Ok(assemble(raw, pricing))
}

/// Update a ranked option after a live price recheck (bypassing the cache).
/// Recomputes fees, delivered total, markup, deal notes and quality per dollar.
pub fn apply_live_prices(
    option: &mut RankedOption,
    advertised_price: f64,
    actual_price: Option<f64>,
    actual_price_source: Option<String>,
    pricing: Pricing,
) {
    if !advertised_price.is_finite() || advertised_price <= 0.0 {
        return;
    }
    let breakdown = price_breakdown(advertised_price, Some(option.delivery_fee), pricing);
    let actual = actual_price.filter(|price| price.is_finite() && *price > 0.0);
    let markup =
        actual.map(|actual| round1((breakdown.advertised_price - actual) / actual * 100.0));
    let preserved: Vec<String> = option
        .deal_notes
        .iter()
        .filter(|note| {
            !note.starts_with("Uber Eats $")
                && !note.starts_with("Price matches")
                && !note.starts_with("Restaurant's own listed price not verified")
        })
        .cloned()
        .collect();
    let mut notes = build_deal_notes(breakdown.advertised_price, actual, markup, None);
    notes.extend(preserved);
    option.advertised_price = breakdown.advertised_price;
    option.delivery_fee = breakdown.delivery_fee;
    option.tax = breakdown.tax;
    option.service_fee = breakdown.service_fee;
    option.tip = breakdown.tip;
    option.total = breakdown.total;
    option.quality_per_dollar = round3(option.quality_score / breakdown.total.max(0.01));
    option.actual_price = actual;
    option.actual_price_source = actual.and(actual_price_source);
    option.price_markup_pct = markup;
    option.deal_notes = notes;
}

fn auto_candidate(
    item: &MenuItem,
    collected: &Collected,
    pricing: &Pricing,
) -> Option<RankedOption> {
    if item.price <= 0.0 {
        return None;
    }
    let restaurant = collected.best_restaurant(&item.restaurant);
    let review = collected.best_review(&item.restaurant);
    let platform_rating = restaurant.and_then(|r| r.rating).or(item.rating);
    let (actual_price, actual_price_source) =
        match collected.price_guess(&item.restaurant, &item.name) {
            Some((price, source)) => (Some(price), source),
            None => (None, None),
        };
    let raw = RawCandidate {
        restaurant: restaurant
            .map(|r| r.name.clone())
            .unwrap_or_else(|| item.restaurant.clone()),
        restaurant_url: restaurant
            .map(|r| r.url.clone())
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| item.restaurant_url.clone()),
        dish: item.name.clone(),
        description: item.description.clone(),
        item_id: item.item_id.clone(),
        advertised_price: item.price,
        delivery_fee: restaurant.and_then(|r| r.delivery_fee),
        platform_rating,
        yelp_rating: review.and_then(|r| r.yelp_rating),
        yelp_review_count: review.and_then(|r| r.yelp_review_count),
        reddit_quality: None,
        review_summary: "Auto-filled from scraped menu data; the agent did not synthesize reviews for this dish.".to_string(),
        why: "Auto-selected by the deterministic value ranker (agent did not rank this dish).".to_string(),
        actual_price,
        actual_price_source,
        promo: restaurant.and_then(|r| r.promo.as_deref()),
    };
    Some(assemble(raw, pricing))
}

fn finalize(mut options: Vec<RankedOption>, warnings: Vec<String>) -> RankOutcome {
    options.sort_by(|a, b| {
        b.quality_per_dollar
            .total_cmp(&a.quality_per_dollar)
            .then_with(|| b.quality_score.total_cmp(&a.quality_score))
            .then_with(|| a.total.total_cmp(&b.total))
            .then_with(|| a.restaurant.cmp(&b.restaurant))
            .then_with(|| a.dish.cmp(&b.dish))
    });
    options.truncate(TARGET_OPTIONS);
    let best = options
        .iter()
        .map(|o| o.quality_per_dollar)
        .fold(0.0_f64, f64::max)
        .max(1e-9);
    for (index, option) in options.iter_mut().enumerate() {
        option.rank = index + 1;
        option.value_index = round1(option.quality_per_dollar / best * 100.0);
    }
    RankOutcome { options, warnings }
}

/// Resolve the agent's picks against scraped data, auto-fill to 10 from any
/// remaining collected dishes, and rank by quality-per-delivered-dollar.
pub fn rank_options(
    inputs: &[CandidateInput],
    collected: &Collected,
    pricing: Pricing,
) -> RankOutcome {
    let mut options = Vec::new();
    let mut warnings = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();

    for input in inputs {
        if input.restaurant.trim().is_empty() || input.dish.trim().is_empty() {
            warnings.push("Skipped an option missing a restaurant or dish name.".to_string());
            continue;
        }
        let key = (
            normalize_text(&input.restaurant),
            normalize_text(&input.dish),
        );
        if !seen.insert(key) {
            warnings.push(format!(
                "Skipped duplicate option: {} / {}",
                input.restaurant, input.dish
            ));
            continue;
        }
        match resolve_input(input, collected, &pricing) {
            Ok(option) => options.push(option),
            Err(message) => warnings.push(message),
        }
    }

    let mut filled = 0usize;
    if options.len() < TARGET_OPTIONS {
        let mut seen_items: HashSet<(String, String)> = options
            .iter()
            .map(|o| (normalize_text(&o.restaurant), normalize_text(&o.dish)))
            .collect();
        let mut auto: Vec<RankedOption> = Vec::new();
        for item in &collected.menus {
            let key = (normalize_text(&item.restaurant), normalize_text(&item.name));
            if !seen_items.insert(key) {
                continue;
            }
            if let Some(option) = auto_candidate(item, collected, &pricing) {
                auto.push(option);
            }
        }
        auto.sort_by(|a, b| {
            b.quality_per_dollar
                .total_cmp(&a.quality_per_dollar)
                .then_with(|| a.total.total_cmp(&b.total))
        });
        for option in auto {
            if options.len() >= TARGET_OPTIONS {
                break;
            }
            options.push(option);
            filled += 1;
        }
    }

    if filled > 0 {
        warnings.push(format!(
            "Auto-filled {filled} option(s) from collected menu data to reach {TARGET_OPTIONS}."
        ));
    }
    if options.len() < TARGET_OPTIONS {
        warnings.push(format!(
            "Only {} unique priced dishes were available; could not reach {TARGET_OPTIONS}.",
            options.len()
        ));
    }
    finalize(options, warnings)
}

/// Deterministic fallback ranking that uses everything collected so far.
pub fn auto_rank(collected: &Collected, pricing: Pricing) -> RankOutcome {
    rank_options(&[], collected, pricing)
}
