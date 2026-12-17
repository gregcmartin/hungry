use hungry::config::Config;
use hungry::scraper::ScraperClient;

fn print_help() {
    println!(
        "hungry {} — AI delivery deal hunter\n\n\
USAGE:\n  hungry [OPTIONS]\n  hungry login   One-time Uber Eats sign-in for automated headless ordering\n\n\
OPTIONS:\n  -h, --help   Show this help\n  -V, --version\n\n\
WHAT IT DOES:\n  Pick a food type, choose a configured delivery address (Home and/or Work),\n  and Hungry researches live Uber Eats menus, Yelp + Reddit reviews, and\n  restaurant-listed prices, then ranks exactly 10 dishes by quality-to-value.\n  The driver tip is always $1.00. In results, press Enter to recheck live\n  prices and confirm; the agent then drives a private headless Camoucat\n  browser to add the dish, check out, and place the order using your saved\n  Uber Eats sign-in and payment method. Run `hungry login` once first.\n\n\
ENVIRONMENT (.env is loaded automatically; ./setup.sh writes it for you):\n  OPENROUTER_API_KEY        Required. OpenRouter API key.\n  HUNGRY_MODEL              OpenRouter model slug (default: deepseek/deepseek-v4.1-flash-1214)\n  HUNGRY_HOME_LABEL         Label for address 1 (default: Home)\n  HUNGRY_HOME_ADDRESS       Address 1 (e.g. 123 Main St, Your City, ST 12345)\n  HUNGRY_HOME_LAT           Latitude for address 1\n  HUNGRY_HOME_LNG           Longitude for address 1\n  HUNGRY_WORK_LABEL         Label for address 2 (default: Work)\n  HUNGRY_WORK_ADDRESS       Address 2 (optional second delivery address)\n  HUNGRY_WORK_LAT           Latitude for address 2\n  HUNGRY_WORK_LNG           Longitude for address 2\n  HUNGRY_TIMEZONE           Optional IANA timezone for the browser (e.g. America/Chicago)\n  HUNGRY_HEADLESS           1 (default) for headless Camoucat, 0 to watch the browser\n  HUNGRY_TAX_PCT            Tax assumption (default 8.25)\n  HUNGRY_SERVICE_FEE_PCT    Service fee assumption (default 15)\n  HUNGRY_DELIVERY_FEE       Fallback delivery fee (default 3.99)\n  HUNGRY_MAX_TURNS          Agent turn cap (default 40)\n  HUNGRY_CACHE_DAYS         Restaurant/menu/review cache TTL in days (default 30; 0 disables)\n  HUNGRY_CACHE_DIR          Cache directory (default ~/.hungry/cache)\n  HUNGRY_SCRAPER_DIR        Scraper sidecar directory (default scraper)\n  HUNGRY_PYTHON             Python interpreter override for the sidecar\n\n\
SETUP:\n  ./setup.sh             One script: deps, browser, key, addresses, build\n\n\
MANUAL:\n  cp .env.example .env   # add OPENROUTER_API_KEY and address variables\n  uv sync --project scraper\n  cd scraper && .venv/bin/python -m camoucat fetch && cd ..\n  ./target/release/hungry login   # one-time Uber Eats sign-in\n  ./target/release/hungry",
        env!("CARGO_PKG_VERSION")
    );
}

async fn run_login(config: &Config) -> anyhow::Result<()> {
    let Some(location) = config.locations.first() else {
        eprintln!(
            "No delivery address configured. Run ./setup.sh or set HUNGRY_HOME_ADDRESS, HUNGRY_HOME_LAT and HUNGRY_HOME_LNG in .env."
        );
        std::process::exit(1);
    };
    let params = serde_json::json!({
        "location": location.address,
        "lat": location.lat,
        "lng": location.lng,
    });
    let scraper = ScraperClient::new(config.scraper_dir.clone(), false, config.python.clone());
    println!(
        "Opening a one-time Uber Eats sign-in window (Camoucat profile: ~/.hungry/camoucat-profile)…"
    );
    println!("Sign in to Uber Eats there; Hungry waits up to 6 minutes and saves the session.");
    println!(
        "After this, orders run headlessly through the agent with no browser window popping up.\n"
    );
    let result = scraper.call("login", params).await;
    match result {
        Ok(value) => {
            let logged_in = value
                .get("logged_in")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let message = value
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("Sign-in finished.");
            println!("{message}");
            scraper.shutdown().await;
            if logged_in {
                Ok(())
            } else {
                std::process::exit(1);
            }
        }
        Err(error) => {
            scraper.shutdown().await;
            eprintln!("Login failed: {error:#}");
            std::process::exit(1);
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = Config::from_env();
    if let Some(arg) = std::env::args().nth(1) {
        match arg.as_str() {
            "login" => {
                return run_login(&config).await;
            }
            "--help" | "-h" => {
                print_help();
                return Ok(());
            }
            "--version" | "-V" => {
                println!("hungry {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            other => {
                eprintln!("Unknown argument: {other}\n");
                print_help();
                std::process::exit(2);
            }
        }
    }
    if let Err(error) = hungry::tui::run(config) {
        eprintln!("hungry: {error:#}");
        std::process::exit(1);
    }
    Ok(())
}
