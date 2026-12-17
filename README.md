# Hungry — AI delivery deal hunter

A colorful terminal app that uses an [AI agent](https://github.com/0xplaygrounds/rig) on OpenRouter (`deepseek/deepseek-v4.1-flash-1214`) to find the best quality-to-value delivery dishes near you, compare Uber Eats prices with restaurants' own menus, and place the order headlessly through a real [Camoucat](https://camoucbrowser.com) browser.

![Hungry TUI](docs/screenshot.png)

> Addresses shown in the screenshot are placeholders. Your real addresses stay in your local `.env` file and are never committed.

## Features

- **Colorful TUI** with 13 food types, configurable Home/Work delivery addresses, live agent activity feed, and a detailed Top 10 results view.
- **Live research**: Uber Eats restaurants and menus, Yelp reviews, Reddit posts/web snippets, and restaurant-listed prices checked against the Uber Eats advertised price.
- **Deterministic ranking**: quality 0–10 divided by delivered total (advertised price + delivery fee + estimated tax + estimated service fee + **$1.00 driver tip, always**). Always returns **10 ranked options** (auto-fills from collected menu data if needed).
- **30-day cache** for restaurants, menus, and reviews so repeat hunts are fast.
- **Live price recheck on Enter**: re-fetches the live Uber Eats item price and restaurant listed price before showing the confirmation screen.
- **Headless agent ordering**: after you confirm, a private headless browser adds the dish to your Uber Eats cart, opens checkout, tries to set a $1.00 tip, presses **Place order**, and reports the confirmation.
- **One-time Uber Eats sign-in** from the TUI or `hungry login`; no browser window pops up while ordering.

## Quick start

Requirements: Rust **1.97.1+** (edition 2024), [uv](https://docs.astral.sh/uv/), Git, and a network connection. Works on macOS and Linux.

```bash
git clone https://github.com/gregcmartin/hungry.git
cd hungry
./setup.sh
```

`setup.sh` is the one-script helper. It will:

1. Check for Rust and uv (printing install links if missing).
2. Install the Python scraper environment with `uv sync --project scraper`.
3. Download the Camoucat browser once (~1.3 GB) if it is not already installed.
4. Ask for your **OpenRouter API key** (get one at <https://openrouter.ai/keys>).
5. Ask for a **Home** address (and an optional second **Work** address), geocode them with OpenStreetMap Nominatim, and write `.env` (permissions `600`).
6. Build the release binary (`cargo build --release`).
7. Offer a one-time Uber Eats sign-in so automated ordering works.

Then run:

```bash
./target/release/hungry
```

You can re-run `./setup.sh` any time to change your addresses, key, or timezone.

## Configuration (`.env`)

Everything is configured in `.env` in the project root; the setup script writes it for you. Copy `.env.example` to `.env` if you prefer manual setup.

| Variable | Default | Description |
| --- | --- | --- |
| `OPENROUTER_API_KEY` | — | **Required.** OpenRouter API key |
| `HUNGRY_MODEL` | `deepseek/deepseek-v4.1-flash-1214` | OpenRouter model slug |
| `HUNGRY_HOME_LABEL` | `Home` | Label for the first delivery address |
| `HUNGRY_HOME_ADDRESS` | — | First delivery address |
| `HUNGRY_HOME_LAT` / `HUNGRY_HOME_LNG` | — | Coordinates for the first address (setup geocodes automatically) |
| `HUNGRY_WORK_LABEL` | `Work` | Label for the optional second delivery address |
| `HUNGRY_WORK_ADDRESS` | — | Optional second delivery address |
| `HUNGRY_WORK_LAT` / `HUNGRY_WORK_LNG` | — | Coordinates for the second address |
| `HUNGRY_TIMEZONE` | host default | Optional IANA timezone for the browser, e.g. `America/Chicago` |
| `HUNGRY_HEADLESS` | `1` | `0` to watch the Camoucat browser while scraping |
| `HUNGRY_TAX_PCT` | `8.25` | Estimated tax percentage used in the ranking total |
| `HUNGRY_SERVICE_FEE_PCT` | `15` | Estimated service fee percentage |
| `HUNGRY_DELIVERY_FEE` | `3.99` | Fallback delivery fee when a restaurant does not expose one |
| `HUNGRY_MAX_TURNS` | `40` | Agent tool-loop cap |
| `HUNGRY_CACHE_DAYS` | `30` | TTL in days for cached restaurants, menus, and reviews (`0` disables caching) |
| `HUNGRY_CACHE_DIR` | `~/.hungry/cache` | On-disk cache directory |
| `HUNGRY_SCRAPER_DIR` | `scraper` | Python sidecar directory |
| `HUNGRY_PYTHON` | — | Optional Python interpreter override for the sidecar |
| `HUNGRY_OPENROUTER_BASE_URL` | — | Optional OpenAI-compatible base URL override |

### Adding or changing addresses manually

```dotenv
HUNGRY_HOME_LABEL=Home
HUNGRY_HOME_ADDRESS=123 Main St, Springfield, IL 62701
HUNGRY_HOME_LAT=39.7817
HUNGRY_HOME_LNG=-89.6501

HUNGRY_WORK_LABEL=Work
HUNGRY_WORK_ADDRESS=456 Market Ave, Springfield, IL 62701
HUNGRY_WORK_LAT=39.7990
HUNGRY_WORK_LNG=-89.6440
```

Leave the `WORK` variables blank to use a single address. Coordinates are needed for Uber Eats location matching; `./setup.sh` geocodes them for you via OpenStreetMap Nominatim.

## Controls

- **Menu:** `↑/↓` or `j/k` select, `1–9` jump, `Enter` choose cuisine, `q` quit.
- **Address:** `↑/↓` or `1/2` select configured address, `Enter` start the hunt, `Esc` back.
- **Hunting:** live stats and agent feed; `Esc` cancel, `q` quit.
- **Results:** `↑/↓` select, `Enter` recheck live prices and open order confirmation, `PgUp/PgDn` or `[ ]` scroll details, `o` open restaurant link, `n` new search, `q` quit.
- **Live Price Check:** automatic (~20–45 s, bypasses cache) then opens confirmation; `Esc` cancel.
- **Confirm Order:** `←/→` or `y/n` choose **No, go back** (default) or **Yes, place this order through the agent**; `Enter` confirm, `Esc` cancel.
- **Order Status:** `Enter` or `l` sign in once when **SIGN-IN REQUIRED**, `r` recheck status, `o` open link, `c` copy link, `Esc` back, `q` quit.

## How ordering works

> **Hungry places real orders.** The Confirm Order screen shows the item, address, and estimated delivered total. Confirming **Yes** authorizes the agent to place that order using your saved Uber Eats account and payment method.

1. **One-time prerequisites** live in a private persistent Camoucat profile at `~/.hungry/camoucat-profile`:
   - **Uber Eats sign-in:** when an order reaches **SIGN-IN REQUIRED**, press **Enter or `l`**. A one-time visible window opens for Uber Eats sign-in; Hungry detects completion, verifies the saved session with a fresh headless browser, closes the window, and retries the order automatically. You can also run `./target/release/hungry login`.
   - **Saved payment method:** a default payment method must already exist on your Uber Eats account. Hungry never asks for, stores, or invents card details.
2. After confirmation, the agent drives a **headless** Camoucat browser: finds the dish, adds it to the Uber Eats cart, clicks to checkout, tries to set the **$1.00** tip, presses **Place order**, and detects the confirmation. No browser window pops up for you to finish checkout.
3. If sign-in or payment is missing, ordering stops and reports **SIGN-IN REQUIRED** or **PAYMENT METHOD NEEDED** with the exact reason. Uber Eats does not offer a consumer OAuth magic link/localhost callback, so the one-time sign-in window is the supported path.

## What the agent does

1. `search_uber_eats` — restaurants advertising delivery near the selected address (ratings, ETA, promos).
2. `get_menu_items` — Uber Eats menus, advertised prices, item IDs, sections.
3. `research_reviews` — Yelp ratings/reviews plus Reddit posts/comments (or search-engine Reddit snippets when Reddit blocks direct access).
4. `check_actual_price` — restaurant's own menu page/PDF lookup via Startpage → DuckDuckGo → Bing, skipping delivery aggregators, to compare listed price vs Uber Eats price.
5. `submit_ranked_options` — the agent submits its 10 picks; a deterministic Rust ranker validates prices against scraped data, computes scores, auto-fills to exactly 10, and locks the Top 10.

Scoring:

- **Quality (0–10):** 45% Yelp rating (rescaled ×2), 30% agent-synthesized Reddit/Yelp sentiment, 25% Uber Eats platform rating. Missing signals are renormalized.
- **Delivered total:** advertised price + delivery fee + estimated tax + estimated service fee + **$1.00 driver tip**.
- **Quality-to-value:** quality ÷ delivered total, ranked descending.

### Caching and live price recheck

- Search results, menus, and reviews are cached on disk for **30 days** (`HUNGRY_CACHE_DAYS`, `HUNGRY_CACHE_DIR`). Cache hits show their age in the live feed.
- Pressing `Enter` on a Results item **bypasses the cache**: a **Live Price Check** fetches a fresh Uber Eats store page (updating the menu cache) and re-runs the restaurant listed-price lookup. The confirmation screen shows whether the price changed and recomputes the delivered total.

## Manual setup

```bash
cp .env.example .env        # add OPENROUTER_API_KEY + address vars
uv sync --project scraper
cd scraper && .venv/bin/python -m camoucat fetch && cd ..
cargo build --release
./target/release/hungry login   # one-time Uber Eats sign-in
./target/release/hungry
```

## Tests

```bash
cargo test
cd scraper && .venv/bin/python -m unittest discover -s tests -v
```

Rust tests cover scoring, the $1.00 tip, Top 10 ranking/auto-fill, live-price recompute, and TUI rendering of every screen. Python tests cover Uber Eats/Yelp/Reddit/menu parsers, the 30-day cache TTL, and sign-in state signals.

## Project layout

- `src/tui.rs` — Ratatui screens: cuisine picker, address picker, hunt feed, results/detail panel, live price check, confirmation, order status.
- `src/agent.rs` — Rig agent + OpenRouter model setup and prompt.
- `src/tools.rs` — Rig tools wired to the scraper, collected state, and ranking submission.
- `src/ranking.rs` — scoring, fees/breakdown, $1 tip, Top 10 ranking, live price recompute.
- `src/collected.rs` — collected restaurants/menus/reviews/price checks with fuzzy matching.
- `src/config.rs` — `.env` configuration, including configurable addresses.
- `src/scraper.rs` — JSON-lines client for the Python sidecar.
- `scraper/hungry_scraper/` — Camoucat browser session, scraping sources, 30-day cache, headless order flow, one-time login helper.
- `tests/` — Rust ranking/TUI tests; Python tests live in `scraper/tests/`.
- `setup.sh` — one-script setup helper.

## Privacy and security

- `.env` is git-ignored and never committed; it holds your OpenRouter key and delivery addresses.
- `./setup.sh` writes `.env` with permissions `600`.
- Your Uber Eats session lives only in `~/.hungry/camoucat-profile` on your machine.
- Scrapes/cache live in `~/.hungry/cache`.
- Hungry never asks for or stores card details; Uber Eats checkout uses the payment method already saved on your account.

## Limitations

- Live scraping is best-effort: Uber Eats/Yelp/Reddit markup and bot checks change often. Parsers fall back between embedded JSON and DOM extraction, and missing data is reported with explicit notes instead of invented.
- Automated checkout depends on Uber Eats' current page layout and a saved payment method. If a step cannot be completed, the TUI reports the exact status and reason.
- Only the files and addresses you configure are used; no personal data is bundled.

## License

MIT — see [LICENSE](LICENSE).
