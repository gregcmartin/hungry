use crate::collected::Collected;
use crate::config::{Config, Location};
use crate::events::{ActivityKind, AgentEvent};
use crate::ranking::{FinalResult, auto_rank, make_final_result};
use crate::scraper::ScraperClient;
use crate::tools::{RunContext, build_tools};
use rig::AgentBuilder;
use rig::providers::openrouter;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};

pub struct RunRequest {
    pub category: String,
    pub location: Location,
    pub config: Config,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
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

pub async fn run_agent(
    request: RunRequest,
    events: Sender<AgentEvent>,
) -> Result<FinalResult, String> {
    let RunRequest {
        category,
        location,
        config,
    } = request;
    let pricing = config.pricing();

    let client = if let Some(base_url) = config.openrouter_base_url.clone() {
        let api_key = std::env::var("OPENROUTER_API_KEY")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| {
                "OPENROUTER_API_KEY is not set. Copy .env.example to .env and add your key."
                    .to_string()
            })?;
        rig::providers::openai::OpenAIConfig::with_key(
            &rig::providers::openai::wire::OPENROUTER,
            api_key,
        )
        .with_base_url(base_url)
        .client()
    } else {
        openrouter::from_env().map_err(|error| {
            format!(
                "OpenRouter is not configured ({error}). Copy .env.example to .env, set OPENROUTER_API_KEY, and try again."
            )
        })?
    };
    let model = client.completion(config.model.clone());
    let scraper = ScraperClient::new(
        config.scraper_dir.clone(),
        config.headless,
        config.python.clone(),
    );

    let ping = scraper
        .call("ping", serde_json::json!({}))
        .await
        .map_err(|error| {
            format!(
                "Scraper sidecar failed to start: {error:#}. Run `uv sync --project scraper` and check HUNGRY_SCRAPER_DIR."
            )
        })?;

    if ping
        .get("browser_installed")
        .and_then(serde_json::Value::as_bool)
        == Some(false)
    {
        let hint = ping
            .get("hint")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("Run `cd scraper && .venv/bin/python -m camoucat fetch` (~1.3 GB) once.");
        scraper.shutdown().await;
        return Err(format!("Camoucat browser is not installed yet. {hint}"));
    }

    let ctx = Arc::new(RunContext {
        collected: Mutex::new(Collected::default()),
        final_result: Mutex::new(None),
        events: Mutex::new(events),
        location: location.clone(),
        category: category.clone(),
        pricing,
        scraper: Arc::clone(&scraper),
    });

    ctx.emit(
        ActivityKind::Info,
        "Scraper sidecar ready (live Camoucat scraping)".to_string(),
    );
    ctx.emit(
        ActivityKind::Info,
        format!(
            "Agent online: OpenRouter model {} for {} → {}",
            config.model, location.label, location.address
        ),
    );

    let preamble = format!(
        "You are Hungry, an AI food-delivery deal hunter. The user is ordering {category} for delivery to {label} ({address}).\n\n\
Mission: use your tools to research the best {category} dishes available on Uber Eats for that address, then rank exactly 10 distinct dishes by quality-to-value ratio. Only use facts returned by tools.\n\n\
How the deterministic ranker scores options when you call submit_ranked_options:\n\
- Quality score (0-10): 45% Yelp rating (rescaled from 5 to 10), 30% your reddit_quality judgment (0-10) based on Yelp + Reddit reviews, 25% Uber Eats platform rating. Missing signals are renormalized.\n\
- Estimated tax is {tax:.2}% and service fee is {service:.2}% of the advertised price; delivery fee comes from scraped data with a ${delivery_fee:.2} fallback. The driver tip is always exactly $1.00 — never change or omit it.\n\
- Delivered total = advertised Uber Eats price + delivery fee + estimated tax + service fee + $1.00 tip.\n\
- Quality-to-value = quality score ÷ delivered total. Higher quality for a lower delivered total ranks higher.\n\
- Actual-vs-advertised: the app compares the restaurant's own listed price with the Uber Eats advertised price and flags markups.\n\n\
Required workflow:\n\
1. Call search_uber_eats with query \"{category}\" (or a tighter food query) to find restaurants advertising delivery near the user.\n\
2. Call get_menu_items for at least 8 of the best-rated or most relevant restaurants. Favor real entrees that travel well; skip drinks and tiny add-ons unless they are exceptional value.\n\
3. Call research_reviews for at least 6 leading restaurants. Judge reddit_quality honestly on 0-10: 8-10 = raved about, 6-7 = positive, 5 = mixed or no data, 3-4 = complaints, 0-2 = avoid. Weigh what reviewers say about the dish and restaurant.\n\
4. Call check_actual_price for at least 6-10 strong candidate dishes. Compare the advertised Uber Eats price with the restaurant's own listed price from the returned evidence. Only pass an actual_price when the evidence clearly supports it; otherwise pass null.\n\
5. Call submit_ranked_options ONCE with exactly 10 distinct dishes (prefer distinct restaurants when possible). Each option needs: restaurant and dish exactly as shown in tool output, reddit_quality, review_summary (1-2 sentences on what diners say), why (one sentence on why it makes the top 10), actual_price if verified (otherwise null), and actual_price_source when verified.\n\
6. After submit_ranked_options succeeds, reply with exactly: DONE\n\n\
Rules:\n\
- Never invent restaurants, prices, ratings, fees, or reviews. If a tool errors, note it and continue.\n\
- Always submit exactly 10 options. If fewer than 10 look strong, still submit your 10 best distinct dishes; the ranker auto-fills any gaps from collected menu data.\n\
- Be efficient: batch independent tool calls in the same turn. Keep going until the ranking is submitted.",
        category = category,
        label = location.label,
        address = location.address,
        tax = pricing.tax_pct,
        service = pricing.service_fee_pct,
        delivery_fee = pricing.default_delivery_fee,
    );

    let tools = build_tools(Arc::clone(&ctx));
    let agent = AgentBuilder::new(model)
        .preamble(preamble)
        .dynamic_tools(tools)
        .default_max_turns(config.max_turns)
        .max_tokens(8192)
        .build();

    let prompt = format!(
        "Find the best {category} delivery deals for {} — {} (lat {:.5}, lng {:.5}). \
Start by calling search_uber_eats with query \"{category}\", follow the required workflow, and finish by calling submit_ranked_options with exactly 10 options.",
        location.label, location.address, location.lat, location.lng
    );

    ctx.emit(
        ActivityKind::Info,
        format!(
            "Hunting {category} for {} · {} · tip fixed at $1.00",
            location.label, location.address
        ),
    );

    let run_result = agent.prompt(prompt).max_turns(config.max_turns).run().await;

    let result = match run_result {
        Ok(response) => {
            let submitted = { lock(&ctx.final_result).clone() };
            if let Some(result) = submitted {
                Ok(result)
            } else {
                fallback_after_agent(
                    &ctx,
                    &format!(
                        "The agent stopped without calling submit_ranked_options (final response: \"{}\").",
                        truncate(&response.output(), 200)
                    ),
                )
            }
        }
        Err(error) => {
            let submitted = { lock(&ctx.final_result).clone() };
            if let Some(result) = submitted {
                Ok(result)
            } else if has_menus(&ctx) {
                let message = format!("Agent run ended early: {error}");
                ctx.emit(ActivityKind::Info, message.clone());
                fallback_after_agent(&ctx, &message)
            } else {
                Err(format!(
                    "Agent run failed before any menus were collected: {error}"
                ))
            }
        }
    };

    scraper.shutdown().await;
    result
}

fn has_menus(ctx: &RunContext) -> bool {
    let collected = lock(&ctx.collected);
    !collected.menus.is_empty()
}

fn fallback_after_agent(ctx: &RunContext, reason: &str) -> Result<FinalResult, String> {
    let outcome = {
        let collected = lock(&ctx.collected);
        auto_rank(&collected, ctx.pricing)
    };
    if outcome.options.is_empty() {
        return Err(format!(
            "{reason} No menu items were collected, so there is nothing to rank yet. Try again."
        ));
    }
    ctx.emit(
        ActivityKind::Rank,
        format!(
            "{reason} Ranking {} collected dishes deterministically from scraped data.",
            outcome.options.len()
        ),
    );
    let mut result = make_final_result(
        &ctx.category,
        &ctx.location.label,
        &ctx.location.address,
        outcome,
        true,
    );
    result.warnings.push(reason.to_string());
    Ok(result)
}
