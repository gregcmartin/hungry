use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Restaurant {
    pub name: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub rating: Option<f64>,
    #[serde(default)]
    pub review_count: Option<u32>,
    #[serde(default)]
    pub delivery_fee: Option<f64>,
    #[serde(default)]
    pub eta_minutes: Option<u32>,
    #[serde(default)]
    pub promo: Option<String>,
    #[serde(default)]
    pub price_bucket: Option<String>,
    #[serde(default)]
    pub categories: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MenuItem {
    #[serde(default)]
    pub restaurant: String,
    #[serde(default)]
    pub restaurant_url: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub price: f64,
    #[serde(default = "default_currency")]
    pub currency: String,
    #[serde(default)]
    pub rating: Option<f64>,
    #[serde(default)]
    pub item_id: Option<String>,
    #[serde(default)]
    pub section: Option<String>,
}

fn default_currency() -> String {
    "USD".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ReviewSnippet {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ReviewDigest {
    #[serde(default)]
    pub restaurant: String,
    #[serde(default)]
    pub yelp_rating: Option<f64>,
    #[serde(default)]
    pub yelp_review_count: Option<u32>,
    #[serde(default)]
    pub yelp_price: Option<String>,
    #[serde(default)]
    pub yelp_url: Option<String>,
    #[serde(default)]
    pub yelp_reviews: Vec<ReviewSnippet>,
    #[serde(default)]
    pub reddit_posts: Vec<ReviewSnippet>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PriceMention {
    #[serde(default)]
    pub price: f64,
    #[serde(default)]
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ActualPriceResult {
    #[serde(default)]
    pub restaurant: String,
    #[serde(default)]
    pub dish: String,
    #[serde(default)]
    pub actual_price_guess: Option<f64>,
    #[serde(default)]
    pub source_url: Option<String>,
    #[serde(default)]
    pub source_title: Option<String>,
    #[serde(default)]
    pub price_mentions: Vec<PriceMention>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UberEatsSearchResponse {
    #[serde(default)]
    pub restaurants: Vec<Restaurant>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UberEatsMenuResponse {
    #[serde(default)]
    pub items: Vec<MenuItem>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize, Default)]
pub struct OrderOutcome {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub item_added: bool,
    #[serde(default)]
    pub sign_in_required: bool,
    #[serde(default)]
    pub order_placed: bool,
    #[serde(default)]
    pub checkout_total: Option<f64>,
    #[serde(default)]
    pub restaurant: Option<String>,
    #[serde(default)]
    pub dish: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize, Default)]
pub struct LivePriceCheck {
    #[serde(default)]
    pub restaurant: String,
    #[serde(default)]
    pub dish: String,
    #[serde(default)]
    pub item_id: Option<String>,
    #[serde(default)]
    pub menu_item_name: Option<String>,
    #[serde(default)]
    pub found: bool,
    #[serde(default)]
    pub advertised_price: Option<f64>,
    #[serde(default)]
    pub cached_price: Option<f64>,
    #[serde(default)]
    pub actual_price: Option<f64>,
    #[serde(default)]
    pub actual_price_source: Option<String>,
    #[serde(default)]
    pub actual_price_checked: bool,
    #[serde(default)]
    pub price_changed: bool,
    #[serde(default)]
    pub checked_at: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize, Default)]
pub struct LoginState {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub logged_in: bool,
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub message: String,
}
