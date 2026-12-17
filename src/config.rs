use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Location {
    pub label: String,
    pub address: String,
    pub lat: f64,
    pub lng: f64,
}

pub const DEFAULT_MODEL: &str = "deepseek/deepseek-v4.1-flash-1214";
pub const DEFAULT_TAX_PCT: f64 = 8.25;
pub const DEFAULT_SERVICE_FEE_PCT: f64 = 15.0;
pub const DEFAULT_DELIVERY_FEE: f64 = 3.99;
pub const DEFAULT_MAX_TURNS: usize = 40;

#[derive(Debug, Clone)]
pub struct Config {
    pub model: String,
    pub headless: bool,
    pub tax_pct: f64,
    pub service_fee_pct: f64,
    pub default_delivery_fee: f64,
    pub scraper_dir: PathBuf,
    pub python: Option<String>,
    pub max_turns: usize,
    pub openrouter_base_url: Option<String>,
    /// Delivery addresses configured through HUNGRY_HOME_* and HUNGRY_WORK_*.
    pub locations: Vec<Location>,
}

impl Config {
    pub fn from_env() -> Self {
        let _ = dotenvy::dotenv();
        let mut locations = Vec::new();
        for (slot, default_label) in [("HOME", "Home"), ("WORK", "Work")] {
            let label = env_string(&format!("HUNGRY_{slot}_LABEL"))
                .unwrap_or_else(|| default_label.to_string());
            let address = env_string(&format!("HUNGRY_{slot}_ADDRESS"));
            let lat = env_f64_opt(&format!("HUNGRY_{slot}_LAT"));
            let lng = env_f64_opt(&format!("HUNGRY_{slot}_LNG"));
            if let (Some(address), Some(lat), Some(lng)) = (address, lat, lng) {
                locations.push(Location {
                    label,
                    address,
                    lat,
                    lng,
                });
            }
        }
        Self {
            model: env_string("HUNGRY_MODEL")
                .or_else(|| env_string("OPENROUTER_MODEL"))
                .unwrap_or_else(|| DEFAULT_MODEL.to_string()),
            headless: env_bool("HUNGRY_HEADLESS", true),
            tax_pct: env_f64("HUNGRY_TAX_PCT", DEFAULT_TAX_PCT),
            service_fee_pct: env_f64("HUNGRY_SERVICE_FEE_PCT", DEFAULT_SERVICE_FEE_PCT),
            default_delivery_fee: env_f64("HUNGRY_DELIVERY_FEE", DEFAULT_DELIVERY_FEE),
            scraper_dir: env_string("HUNGRY_SCRAPER_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("scraper")),
            python: env_string("HUNGRY_PYTHON"),
            max_turns: env_usize("HUNGRY_MAX_TURNS", DEFAULT_MAX_TURNS),
            openrouter_base_url: env_string("HUNGRY_OPENROUTER_BASE_URL")
                .or_else(|| env_string("OPENROUTER_BASE_URL")),
            locations,
        }
    }

    pub fn pricing(&self) -> crate::ranking::Pricing {
        crate::ranking::Pricing {
            tax_pct: self.tax_pct,
            service_fee_pct: self.service_fee_pct,
            default_delivery_fee: self.default_delivery_fee,
        }
    }
}

fn env_string(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn env_bool(key: &str, default: bool) -> bool {
    match env_string(key) {
        Some(value) => matches!(
            value.to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        None => default,
    }
}

fn env_f64_opt(key: &str) -> Option<f64> {
    env_string(key)
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite())
}

fn env_f64(key: &str, default: f64) -> f64 {
    env_f64_opt(key).unwrap_or(default)
}

fn env_usize(key: &str, default: usize) -> usize {
    env_string(key)
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(default)
}
