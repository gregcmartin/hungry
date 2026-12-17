use crate::agent::{RunRequest, run_agent};
use crate::config::{Config, Location};
use crate::events::{ActivityKind, AgentEvent, Stats};
use crate::models::{LivePriceCheck, LoginState, OrderOutcome};
use crate::ranking::{FinalResult, RankedOption, apply_live_prices};
use crate::scraper::ScraperClient;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Alignment, Constraint, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};
use std::io::Write;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

const ORANGE: Color = Color::Rgb(255, 122, 0);
const GOLD: Color = Color::Rgb(255, 200, 40);
const RED: Color = Color::Rgb(255, 77, 109);
const PINK: Color = Color::Rgb(255, 105, 180);
const CYAN: Color = Color::Rgb(76, 201, 240);
const GREEN: Color = Color::Rgb(122, 229, 130);
const MINT: Color = Color::Rgb(46, 204, 170);
const PURPLE: Color = Color::Rgb(160, 120, 255);
const DIM: Color = Color::Rgb(128, 134, 150);
const FAINT: Color = Color::Rgb(78, 84, 100);
const LIME: Color = Color::Rgb(190, 230, 90);
const TEXT: Color = Color::Rgb(236, 238, 244);
const SILVER: Color = Color::Rgb(190, 198, 210);
const BRONZE: Color = Color::Rgb(210, 140, 80);
const DARK: Color = Color::Rgb(22, 16, 8);
const SELECT_BG: Color = Color::Rgb(58, 38, 12);

const LOGO: [&str; 6] = [
    " ██╗  ██╗ ██╗   ██╗ ███╗   ██╗  ██████╗  ██████╗  ██╗   ██╗",
    " ██║  ██║ ██║   ██║ ████╗  ██║ ██╔════╝  ██╔══██╗ ╚██╗ ██╔╝",
    " ███████║ ██║   ██║ ██╔██╗ ██║ ██║  ███╗ ██████╔╝  ╚████╔╝ ",
    " ██╔══██║ ██║   ██║ ██║╚██╗██║ ██║   ██║ ██╔══██╗   ╚██╔╝  ",
    " ██║  ██║ ╚██████╔╝ ██║ ╚████║ ╚██████╔╝ ██║  ██║    ██║   ",
    " ╚═╝  ╚═╝  ╚═════╝  ╚═╝  ╚═══╝  ╚═════╝  ╚═╝  ╚═╝    ╚═╝   ",
];
const LOGO_COLORS: [Color; 6] = [RED, ORANGE, GOLD, GREEN, MINT, CYAN];
const GRADIENT: [Color; 6] = [RED, ORANGE, GOLD, GREEN, MINT, CYAN];
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

struct FoodCategory {
    name: &'static str,
    tagline: &'static str,
    blurb: &'static str,
    accent: Color,
}

const CATEGORIES: [FoodCategory; 13] = [
    FoodCategory {
        name: "Pizza",
        tagline: "slice & crust",
        blurb: "Chewy crust, melty cheese, and box-fresh savings — the classic delivery value play.",
        accent: RED,
    },
    FoodCategory {
        name: "Burgers",
        tagline: "smash & stack",
        blurb: "Smash patties, crinkle fries, and sauce-forward stacks that travel well.",
        accent: ORANGE,
    },
    FoodCategory {
        name: "Sushi",
        tagline: "rolls & nigiri",
        blurb: "Rolls and nigiri that survive the ride — look for fresh specials and combo boxes.",
        accent: PINK,
    },
    FoodCategory {
        name: "Tacos",
        tagline: "al pastor",
        blurb: "Street tacos, quesadillas, and queso — packed for delivery and built to share.",
        accent: GOLD,
    },
    FoodCategory {
        name: "Thai",
        tagline: "curry & wok",
        blurb: "Curries, noodles, and chili-oil heat with big-portion value.",
        accent: GREEN,
    },
    FoodCategory {
        name: "Vietnamese",
        tagline: "pho & banh mi",
        blurb: "Brothy pho, banh mi, and fresh vermicelli bowls at usually great prices.",
        accent: LIME,
    },
    FoodCategory {
        name: "Indian",
        tagline: "curry & naan",
        blurb: "Rich curries, biryani, and fresh naan — leftovers guaranteed.",
        accent: ORANGE,
    },
    FoodCategory {
        name: "Chinese",
        tagline: "wok & dumplings",
        blurb: "Wok-fired classics and dumpling baskets built for sharing.",
        accent: MINT,
    },
    FoodCategory {
        name: "Fried Chicken",
        tagline: "crispy birds",
        blurb: "Crispy birds, spicy tenders, and comforting sides.",
        accent: RED,
    },
    FoodCategory {
        name: "Wings",
        tagline: "sauced & tossed",
        blurb: "Sauced, tossed, and built for sharing — count the wing-per-dollar.",
        accent: PINK,
    },
    FoodCategory {
        name: "Ramen",
        tagline: "broth bowls",
        blurb: "Broth-forward bowls that travel well when packed right.",
        accent: CYAN,
    },
    FoodCategory {
        name: "Salads",
        tagline: "greens & grains",
        blurb: "Grain bowls, greens, and feel-good fuel with lighter delivered totals.",
        accent: GREEN,
    },
    FoodCategory {
        name: "Desserts",
        tagline: "sweet deals",
        blurb: "Cookies, cakes, ice cream, and late-night sweet deals.",
        accent: PURPLE,
    },
];

#[derive(Debug, Clone)]
struct ActivityEntry {
    kind: ActivityKind,
    message: String,
    elapsed: String,
}

struct HuntingState {
    category: String,
    location: Location,
    rx: Receiver<AgentEvent>,
    handle: Option<tokio::task::JoinHandle<()>>,
    activities: Vec<ActivityEntry>,
    stats: Stats,
    started: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OrderChoice {
    Cancel,
    Place,
}

struct ConfirmOrderState {
    result: FinalResult,
    selected: usize,
    choice: OrderChoice,
    verification: Option<Result<LivePriceCheck, String>>,
}

enum VerifyEvent {
    Outcome(Result<LivePriceCheck, String>),
}

struct VerifyingState {
    result: FinalResult,
    selected: usize,
    rx: Receiver<VerifyEvent>,
    scraper: Arc<ScraperClient>,
    started: Instant,
}

enum OrderEvent {
    Outcome(Result<OrderOutcome, String>),
    Stage(String),
}

struct OrderStatusState {
    result: FinalResult,
    selected: usize,
    stage: String,
    outcome: Option<OrderOutcome>,
    error: Option<String>,
    pending: bool,
    signing_in: bool,
    rx: Receiver<OrderEvent>,
    tx: Sender<OrderEvent>,
    scraper: Arc<ScraperClient>,
    started: Instant,
}

struct ErrorState {
    message: String,
    category: String,
    location: Option<Location>,
}

enum Screen {
    Menu {
        selected: usize,
    },
    Location {
        category: String,
        selected: usize,
    },
    Hunting(HuntingState),
    Results {
        result: FinalResult,
        selected: usize,
        detail_scroll: u16,
    },
    Verifying(VerifyingState),
    ConfirmOrder(ConfirmOrderState),
    OrderStatus(Box<OrderStatusState>),
    Error(ErrorState),
}

struct AppState {
    screen: Option<Screen>,
}

pub fn run(config: Config) -> anyhow::Result<()> {
    let mut terminal = ratatui::init();
    let result = run_app(&mut terminal, &config);
    ratatui::restore();
    result
}

fn run_app(terminal: &mut DefaultTerminal, config: &Config) -> anyhow::Result<()> {
    let mut state = AppState {
        screen: Some(Screen::Menu { selected: 0 }),
    };
    loop {
        state.poll_events(config);
        terminal.draw(|frame| draw(frame, &state, config))?;
        if !event::poll(Duration::from_millis(70))? {
            continue;
        }
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press && state.handle_key(key, config) => {
                return Ok(());
            }
            _ => {}
        }
    }
}

impl AppState {
    fn poll_events(&mut self, config: &Config) {
        let mut finished: Option<Result<FinalResult, String>> = None;
        if let Some(Screen::Hunting(hunting)) = self.screen.as_mut() {
            while let Ok(event) = hunting.rx.try_recv() {
                match event {
                    AgentEvent::Activity(activity) => {
                        hunting.activities.push(ActivityEntry {
                            kind: activity.kind,
                            message: activity.message,
                            elapsed: format_elapsed(hunting.started.elapsed().as_secs()),
                        });
                        if hunting.activities.len() > 400 {
                            hunting.activities.drain(0..100);
                        }
                    }
                    AgentEvent::Stats(stats) => hunting.stats = stats,
                    AgentEvent::Finished(result) => finished = Some(result),
                }
            }
        }
        if let Some(outcome) = finished {
            let (category, location) = match self.screen.as_ref() {
                Some(Screen::Hunting(hunting)) => {
                    (hunting.category.clone(), Some(hunting.location.clone()))
                }
                _ => (String::new(), None),
            };
            match outcome {
                Ok(result) => {
                    self.screen = Some(Screen::Results {
                        result,
                        selected: 0,
                        detail_scroll: 0,
                    });
                }
                Err(message) => {
                    self.screen = Some(Screen::Error(ErrorState {
                        message,
                        category,
                        location,
                    }));
                }
            }
        }
        if let Some(Screen::OrderStatus(order)) = self.screen.as_mut() {
            while let Ok(event) = order.rx.try_recv() {
                match event {
                    OrderEvent::Stage(stage) => {
                        order.stage = stage;
                    }
                    OrderEvent::Outcome(result) => {
                        order.pending = false;
                        order.signing_in = false;
                        match result {
                            Ok(outcome) => {
                                order.stage = outcome.message.clone();
                                order.outcome = Some(outcome);
                                order.error = None;
                            }
                            Err(message) => {
                                order.error = Some(message);
                            }
                        }
                    }
                }
            }
        }
        let mut verify_done: Option<Result<LivePriceCheck, String>> = None;
        if let Some(Screen::Verifying(verify)) = self.screen.as_ref() {
            while let Ok(VerifyEvent::Outcome(result)) = verify.rx.try_recv() {
                verify_done = Some(result);
            }
        }
        if let Some(outcome) = verify_done
            && let Some(Screen::Verifying(verify)) = self.screen.take()
        {
            shutdown_scraper(Arc::clone(&verify.scraper));
            let mut result = verify.result;
            let selected = verify.selected;
            let pricing = config.pricing();
            let verification = match outcome {
                Ok(check) => {
                    if check.found
                        && let Some(advertised) = check.advertised_price
                        && let Some(option) = result.options.get_mut(selected)
                    {
                        apply_live_prices(
                            option,
                            advertised,
                            check.actual_price,
                            check.actual_price_source.clone(),
                            pricing,
                        );
                    }
                    Ok(check)
                }
                Err(error) => Err(error),
            };
            self.screen = Some(Screen::ConfirmOrder(ConfirmOrderState {
                result,
                selected,
                choice: OrderChoice::Cancel,
                verification: Some(verification),
            }));
        }
    }

    fn start_verification(&mut self, result: FinalResult, selected: usize, config: &Config) {
        let Some(params) = build_order_params(&result, selected, &config.locations) else {
            return;
        };
        let scraper = ScraperClient::new(config.scraper_dir.clone(), true, config.python.clone());
        let (tx, rx) = std::sync::mpsc::channel::<VerifyEvent>();
        let task_scraper = Arc::clone(&scraper);
        tokio::spawn(async move {
            let outcome = fetch_live_price_check(&task_scraper, params).await;
            let _ = tx.send(VerifyEvent::Outcome(outcome));
        });
        self.screen = Some(Screen::Verifying(VerifyingState {
            result,
            selected,
            rx,
            scraper,
            started: Instant::now(),
        }));
    }

    fn start_order(&mut self, result: FinalResult, selected: usize, config: &Config) {
        let Some(option) = result.options.get(selected).cloned() else {
            return;
        };
        let Some(location) = config
            .locations
            .iter()
            .find(|loc| {
                loc.label == result.location_label || loc.address == result.location_address
            })
            .or_else(|| config.locations.first())
            .cloned()
        else {
            return;
        };
        let scraper = ScraperClient::new(config.scraper_dir.clone(), true, config.python.clone());
        let (tx, rx) = std::sync::mpsc::channel::<OrderEvent>();
        let tx_clone = tx.clone();
        let task_scraper = Arc::clone(&scraper);
        let params = serde_json::json!({
            "restaurant": option.restaurant,
            "dish": option.dish,
            "item_id": option.item_id,
            "restaurant_url": option.restaurant_url,
            "price": option.advertised_price,
            "total": option.total,
            "location": location.address,
            "lat": location.lat,
            "lng": location.lng,
        });
        tokio::spawn(async move {
            let outcome = fetch_start_order(&task_scraper, params).await;
            let _ = tx_clone.send(OrderEvent::Outcome(outcome));
        });
        let stage = format!(
            "Driving Uber Eats headlessly: adding {} — {} to cart, opening checkout, and placing the order…",
            option.restaurant, option.dish
        );
        self.screen = Some(Screen::OrderStatus(Box::new(OrderStatusState {
            result,
            selected,
            stage,
            outcome: None,
            error: None,
            pending: true,
            signing_in: false,
            rx,
            tx,
            scraper,
            started: Instant::now(),
        })));
    }

    fn start_hunt(&mut self, category: String, location: Location, config: &Config) {
        let (tx, rx) = std::sync::mpsc::channel::<AgentEvent>();
        let request = RunRequest {
            category: category.clone(),
            location: location.clone(),
            config: config.clone(),
        };
        let handle = tokio::spawn(async move {
            let result = run_agent(request, tx.clone()).await;
            let _ = tx.send(AgentEvent::Finished(result));
        });
        self.screen = Some(Screen::Hunting(HuntingState {
            category,
            location,
            rx,
            handle: Some(handle),
            activities: Vec::new(),
            stats: Stats::default(),
            started: Instant::now(),
        }));
    }

    fn handle_key(&mut self, key: KeyEvent, config: &Config) -> bool {
        if key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('c')) {
            if let Some(Screen::Hunting(hunting)) = self.screen.as_mut()
                && let Some(handle) = hunting.handle.take()
            {
                handle.abort();
            }
            return true;
        }
        let Some(screen) = self.screen.take() else {
            return true;
        };
        let mut quit = false;
        match screen {
            Screen::Menu { selected } => match key.code {
                KeyCode::Char('q') | KeyCode::Esc => quit = true,
                KeyCode::Up | KeyCode::Char('k') => {
                    self.screen = Some(Screen::Menu {
                        selected: if selected == 0 {
                            CATEGORIES.len() - 1
                        } else {
                            selected - 1
                        },
                    });
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.screen = Some(Screen::Menu {
                        selected: (selected + 1) % CATEGORIES.len(),
                    });
                }
                KeyCode::Char(ch) if ch.is_ascii_digit() => {
                    let wanted = ch.to_digit(10).unwrap_or(0) as usize;
                    let next = if (1..=CATEGORIES.len()).contains(&wanted) {
                        wanted - 1
                    } else {
                        selected
                    };
                    self.screen = Some(Screen::Menu { selected: next });
                }
                KeyCode::Enter => {
                    let category = CATEGORIES[selected].name.to_string();
                    if config.locations.is_empty() {
                        self.screen = Some(Screen::Error(ErrorState {
                            message: "No delivery addresses configured. Run ./setup.sh or copy .env.example to .env and set HUNGRY_HOME_ADDRESS, HUNGRY_HOME_LAT and HUNGRY_HOME_LNG (and optionally HUNGRY_WORK_*).".to_string(),
                            category,
                            location: None,
                        }));
                    } else {
                        self.screen = Some(Screen::Location {
                            category,
                            selected: 0,
                        });
                    }
                }
                _ => self.screen = Some(Screen::Menu { selected }),
            },
            Screen::Location { category, selected } => {
                let count = config.locations.len();
                match key.code {
                    KeyCode::Char('q') => quit = true,
                    KeyCode::Esc => {
                        let index = CATEGORIES
                            .iter()
                            .position(|item| item.name == category)
                            .unwrap_or(0);
                        self.screen = Some(Screen::Menu { selected: index });
                    }
                    KeyCode::Up | KeyCode::Char('k') if count > 0 => {
                        self.screen = Some(Screen::Location {
                            category,
                            selected: if selected == 0 {
                                count - 1
                            } else {
                                selected - 1
                            },
                        });
                    }
                    KeyCode::Down | KeyCode::Char('j') if count > 0 => {
                        self.screen = Some(Screen::Location {
                            category,
                            selected: (selected + 1) % count,
                        });
                    }
                    KeyCode::Char('1') | KeyCode::Char('2') if count > 0 => {
                        let index = if key.code == KeyCode::Char('2') { 1 } else { 0 };
                        if index < count {
                            let location = config.locations[index].clone();
                            self.start_hunt(category, location, config);
                        } else {
                            self.screen = Some(Screen::Location { category, selected });
                        }
                    }
                    KeyCode::Enter if count > 0 => {
                        let location = config.locations[selected.min(count - 1)].clone();
                        self.start_hunt(category, location, config);
                    }
                    _ => self.screen = Some(Screen::Location { category, selected }),
                }
            }
            Screen::Hunting(mut hunting) => match key.code {
                KeyCode::Char('q') => {
                    if let Some(handle) = hunting.handle.take() {
                        handle.abort();
                    }
                    quit = true;
                }
                KeyCode::Esc => {
                    if let Some(handle) = hunting.handle.take() {
                        handle.abort();
                    }
                    let index = CATEGORIES
                        .iter()
                        .position(|item| item.name == hunting.category)
                        .unwrap_or(0);
                    self.screen = Some(Screen::Menu { selected: index });
                }
                _ => self.screen = Some(Screen::Hunting(hunting)),
            },
            Screen::Results {
                result,
                mut selected,
                mut detail_scroll,
            } => match key.code {
                KeyCode::Char('q') => quit = true,
                KeyCode::Esc | KeyCode::Char('n') => {
                    let index = CATEGORIES
                        .iter()
                        .position(|item| item.name == result.category)
                        .unwrap_or(0);
                    self.screen = Some(Screen::Menu { selected: index });
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    if selected > 0 {
                        selected -= 1;
                        detail_scroll = 0;
                    }
                    self.screen = Some(Screen::Results {
                        result,
                        selected,
                        detail_scroll,
                    });
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if selected + 1 < result.options.len() {
                        selected += 1;
                        detail_scroll = 0;
                    }
                    self.screen = Some(Screen::Results {
                        result,
                        selected,
                        detail_scroll,
                    });
                }
                KeyCode::Enter => {
                    if selected < result.options.len() {
                        self.start_verification(result, selected, config);
                    } else {
                        self.screen = Some(Screen::Results {
                            result,
                            selected,
                            detail_scroll,
                        });
                    }
                }
                KeyCode::PageDown | KeyCode::Char(']') => {
                    detail_scroll = detail_scroll.saturating_add(4);
                    self.screen = Some(Screen::Results {
                        result,
                        selected,
                        detail_scroll,
                    });
                }
                KeyCode::PageUp | KeyCode::Char('[') => {
                    detail_scroll = detail_scroll.saturating_sub(4);
                    self.screen = Some(Screen::Results {
                        result,
                        selected,
                        detail_scroll,
                    });
                }
                KeyCode::Char('o') => {
                    if let Some(option) = result.options.get(selected) {
                        let url = if !option.restaurant_url.trim().is_empty() {
                            option.restaurant_url.clone()
                        } else {
                            String::new()
                        };
                        if !url.is_empty() {
                            open_in_browser(&url);
                        }
                    }
                    self.screen = Some(Screen::Results {
                        result,
                        selected,
                        detail_scroll,
                    });
                }
                _ => {
                    self.screen = Some(Screen::Results {
                        result,
                        selected,
                        detail_scroll,
                    });
                }
            },
            Screen::Verifying(verify) => match key.code {
                KeyCode::Char('q') => {
                    shutdown_scraper(Arc::clone(&verify.scraper));
                    quit = true;
                }
                KeyCode::Esc => {
                    shutdown_scraper(Arc::clone(&verify.scraper));
                    self.screen = Some(Screen::Results {
                        result: verify.result,
                        selected: verify.selected,
                        detail_scroll: 0,
                    });
                }
                _ => self.screen = Some(Screen::Verifying(verify)),
            },
            Screen::ConfirmOrder(mut confirm) => match key.code {
                KeyCode::Char('q') => quit = true,
                KeyCode::Esc => {
                    self.screen = Some(Screen::Results {
                        result: confirm.result,
                        selected: confirm.selected,
                        detail_scroll: 0,
                    });
                }
                KeyCode::Left
                | KeyCode::Right
                | KeyCode::Up
                | KeyCode::Down
                | KeyCode::Tab
                | KeyCode::BackTab
                | KeyCode::Char('h')
                | KeyCode::Char('l')
                | KeyCode::Char('j')
                | KeyCode::Char('k') => {
                    confirm.choice = match confirm.choice {
                        OrderChoice::Cancel => OrderChoice::Place,
                        OrderChoice::Place => OrderChoice::Cancel,
                    };
                    self.screen = Some(Screen::ConfirmOrder(confirm));
                }
                KeyCode::Char('y') => {
                    confirm.choice = OrderChoice::Place;
                    self.screen = Some(Screen::ConfirmOrder(confirm));
                }
                KeyCode::Char('n') => {
                    confirm.choice = OrderChoice::Cancel;
                    self.screen = Some(Screen::ConfirmOrder(confirm));
                }
                KeyCode::Enter => {
                    let selected = confirm.selected;
                    if confirm.choice == OrderChoice::Place {
                        self.start_order(confirm.result, selected, config);
                    } else {
                        self.screen = Some(Screen::Results {
                            result: confirm.result,
                            selected,
                            detail_scroll: 0,
                        });
                    }
                }
                _ => self.screen = Some(Screen::ConfirmOrder(confirm)),
            },
            Screen::OrderStatus(mut order) => match key.code {
                KeyCode::Char('q') => {
                    shutdown_scraper(Arc::clone(&order.scraper));
                    quit = true;
                }
                KeyCode::Esc => {
                    shutdown_scraper(Arc::clone(&order.scraper));
                    self.screen = Some(Screen::Results {
                        result: order.result,
                        selected: order.selected,
                        detail_scroll: 0,
                    });
                }
                KeyCode::Char('l') | KeyCode::Enter => {
                    let sign_in_needed = order
                        .outcome
                        .as_ref()
                        .map(|outcome| outcome.status == "sign_in_required")
                        .unwrap_or(false);
                    if sign_in_needed && !order.pending {
                        begin_sign_in(&mut order, &config.locations);
                    }
                    self.screen = Some(Screen::OrderStatus(order));
                }
                KeyCode::Char('r') => {
                    if !order.pending {
                        order.pending = true;
                        let scraper = Arc::clone(&order.scraper);
                        let tx = order.tx.clone();
                        tokio::spawn(async move {
                            let result = fetch_order_status(&scraper).await;
                            let _ = tx.send(OrderEvent::Outcome(result));
                        });
                    }
                    self.screen = Some(Screen::OrderStatus(order));
                }
                KeyCode::Char('o') => {
                    let url = order
                        .outcome
                        .as_ref()
                        .and_then(|outcome| outcome.url.clone())
                        .filter(|url| !url.trim().is_empty())
                        .or_else(|| {
                            order
                                .result
                                .options
                                .get(order.selected)
                                .map(|option| option.restaurant_url.clone())
                        });
                    if let Some(url) = url {
                        open_in_browser(&url);
                    }
                    self.screen = Some(Screen::OrderStatus(order));
                }
                KeyCode::Char('c') => {
                    let url = order
                        .outcome
                        .as_ref()
                        .and_then(|outcome| outcome.url.clone())
                        .or_else(|| {
                            order
                                .result
                                .options
                                .get(order.selected)
                                .map(|option| option.restaurant_url.clone())
                        });
                    if let Some(url) = url {
                        copy_to_clipboard(&url);
                    }
                    self.screen = Some(Screen::OrderStatus(order));
                }
                _ => self.screen = Some(Screen::OrderStatus(order)),
            },
            Screen::Error(error_state) => match key.code {
                KeyCode::Char('q') => quit = true,
                KeyCode::Esc => {
                    let index = CATEGORIES
                        .iter()
                        .position(|item| item.name == error_state.category)
                        .unwrap_or(0);
                    self.screen = Some(Screen::Menu { selected: index });
                }
                KeyCode::Enter | KeyCode::Char('r') => {
                    if let Some(location) = error_state.location {
                        let category = if error_state.category.is_empty() {
                            CATEGORIES[0].name.to_string()
                        } else {
                            error_state.category.clone()
                        };
                        self.start_hunt(category, location, config);
                    } else {
                        self.screen = Some(Screen::Menu { selected: 0 });
                    }
                }
                _ => self.screen = Some(Screen::Error(error_state)),
            },
        }
        quit
    }
}

fn draw(frame: &mut Frame, state: &AppState, config: &Config) {
    let area = frame.area();
    if area.width < 76 || area.height < 20 {
        draw_too_small(frame, area);
        return;
    }
    match state.screen.as_ref() {
        Some(Screen::Menu { selected }) => draw_menu(frame, area, *selected, config),
        Some(Screen::Location { category, selected }) => {
            draw_location(frame, area, category, *selected, config);
        }
        Some(Screen::Hunting(hunting)) => draw_hunting(frame, area, hunting),
        Some(Screen::Results {
            result,
            selected,
            detail_scroll,
        }) => draw_results(frame, area, result, *selected, *detail_scroll, config),
        Some(Screen::Verifying(verify)) => draw_verifying(frame, area, verify),
        Some(Screen::ConfirmOrder(confirm)) => draw_confirm_order(frame, area, confirm, config),
        Some(Screen::OrderStatus(order)) => draw_order_status(frame, area, order),
        Some(Screen::Error(error_state)) => draw_error(frame, area, error_state),
        None => {}
    }
}

fn gradient_rule(width: usize) -> Line<'static> {
    let width = width.max(1);
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (index, color) in GRADIENT.iter().enumerate() {
        let count = width / GRADIENT.len() + usize::from(index < width % GRADIENT.len());
        if count > 0 {
            spans.push(Span::styled("━".repeat(count), Style::new().fg(*color)));
        }
    }
    Line::from(spans)
}

fn brand_lines() -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = LOGO
        .iter()
        .enumerate()
        .map(|(index, row)| {
            Line::from(Span::styled(
                row.to_string(),
                Style::new()
                    .fg(LOGO_COLORS[index])
                    .add_modifier(Modifier::BOLD),
            ))
            .centered()
        })
        .collect();
    lines.push(
        Line::from(vec![
            Span::styled(
                "AI DELIVERY DEAL HUNTER",
                Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ·  ", Style::new().fg(FAINT)),
            Span::styled("$1 driver tip, always", Style::new().fg(GREEN)),
            Span::styled("  ·  ", Style::new().fg(FAINT)),
            Span::styled("Top 10 by quality ÷ delivered cost", Style::new().fg(CYAN)),
        ])
        .centered(),
    );
    lines
}

fn draw_brand(frame: &mut Frame, area: ratatui::layout::Rect) {
    if area.height >= 7 {
        let lines = brand_lines();
        let text = Text::from(lines);
        frame.render_widget(Paragraph::new(text).alignment(Alignment::Center), area);
    } else {
        let lines = vec![
            Line::from(vec![
                Span::styled(
                    " HUNGRY ",
                    Style::new()
                        .fg(Color::Black)
                        .bg(GOLD)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(" AI delivery deal hunter  ", Style::new().fg(TEXT)),
                Span::styled("$1 tip always", Style::new().fg(GREEN)),
                Span::styled("  live web ", Style::new().fg(CYAN)),
            ]),
            gradient_rule(area.width as usize),
        ];
        frame.render_widget(Paragraph::new(Text::from(lines)), area);
    }
}

fn border(color: Color) -> Style {
    Style::new().fg(color)
}

fn key_hint(key: &str, label: &str, color: Color) -> Vec<Span<'static>> {
    vec![
        Span::styled(
            format!(" {key} "),
            Style::new()
                .fg(Color::Black)
                .bg(color)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!(" {label}  "), Style::new().fg(TEXT)),
    ]
}

fn hint_line(hints: &[(&str, &str, Color)]) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = vec![Span::raw(" ")];
    for (key, label, color) in hints {
        spans.extend(key_hint(key, label, *color));
    }
    Line::from(spans)
}

fn draw_menu(frame: &mut Frame, area: ratatui::layout::Rect, selected: usize, config: &Config) {
    let header_height = if area.height >= 26 { 8 } else { 3 };
    let chunks = Layout::vertical([
        Constraint::Length(header_height),
        Constraint::Min(10),
        Constraint::Length(1),
    ])
    .split(area);
    draw_brand(frame, chunks[0]);

    let body = Layout::horizontal([Constraint::Percentage(56), Constraint::Percentage(44)])
        .split(chunks[1]);
    let left_width = body[0].width.saturating_sub(2) as usize;
    let mut rows: Vec<Line<'static>> = Vec::new();
    for (index, category) in CATEGORIES.iter().enumerate() {
        let is_selected = index == selected;
        if is_selected {
            let text = format!(
                "▸ {:02}  {:<16} {}",
                index + 1,
                category.name,
                category.tagline
            );
            let padded = pad_to(text, left_width);
            rows.push(Line::from(Span::styled(
                padded,
                Style::new().fg(DARK).bg(GOLD).add_modifier(Modifier::BOLD),
            )));
        } else {
            rows.push(Line::from(vec![
                Span::styled(
                    format!("  {:02}  ", index + 1),
                    Style::new().fg(category.accent),
                ),
                Span::styled(
                    format!("{:<16}", category.name),
                    Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
                ),
                Span::styled(category.tagline.to_string(), Style::new().fg(DIM)),
            ]));
        }
    }
    let list = Paragraph::new(Text::from(rows)).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(border(ORANGE))
            .title(Span::styled(
                " PICK A CRAVING ",
                Style::new().fg(ORANGE).add_modifier(Modifier::BOLD),
            ))
            .title_style(Style::new()),
    );
    frame.render_widget(list, body[0]);

    let category = &CATEGORIES[selected.min(CATEGORIES.len() - 1)];
    let details = vec![
        Line::from(Span::styled(
            category.name.to_uppercase(),
            Style::new()
                .fg(category.accent)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            category.blurb.to_string(),
            Style::new().fg(TEXT),
        )),
        Line::raw(""),
        Line::from(Span::styled(
            "HOW HUNGRY WORKS",
            Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            "  1  Search Uber Eats near your address",
            Style::new().fg(TEXT),
        )),
        Line::from(Span::styled(
            "  2  Pull menus + advertised prices",
            Style::new().fg(TEXT),
        )),
        Line::from(Span::styled(
            "  3  Scan Yelp + Reddit reviews",
            Style::new().fg(TEXT),
        )),
        Line::from(Span::styled(
            "  4  Compare with the restaurant's own menu",
            Style::new().fg(TEXT),
        )),
        Line::from(Span::styled(
            "  5  Rank Top 10 by quality ÷ delivered cost",
            Style::new().fg(TEXT),
        )),
        Line::raw(""),
        Line::from(Span::styled(
            "THE FINE PRINT",
            Style::new().fg(CYAN).add_modifier(Modifier::BOLD),
        )),
        Line::from(vec![
            Span::styled("  Tip: ", Style::new().fg(DIM)),
            Span::styled(
                "always $1.00",
                Style::new().fg(GREEN).add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ·  always 10 options", Style::new().fg(DIM)),
        ]),
        Line::from(Span::styled(
            format!(
                "  Fees: {:.2}% tax · {:.2}% service + delivery",
                config.tax_pct, config.service_fee_pct
            ),
            Style::new().fg(DIM),
        )),
        Line::from(Span::styled(
            format!("  Model: {}", config.model),
            Style::new().fg(DIM),
        )),
        Line::from(Span::styled(
            "  Data: Live Camoucat scraping (Uber Eats, Yelp, Reddit)",
            Style::new().fg(CYAN),
        )),
        Line::raw(""),
        Line::from(Span::styled(
            if config.locations.is_empty() {
                "Addresses: not configured — run ./setup.sh".to_string()
            } else {
                format!(
                    "Addresses: {}",
                    config
                        .locations
                        .iter()
                        .map(|location| location.label.as_str())
                        .collect::<Vec<_>>()
                        .join(" · ")
                )
            },
            Style::new().fg(if config.locations.is_empty() {
                ORANGE
            } else {
                DIM
            }),
        )),
    ];
    let details_widget = Paragraph::new(Text::from(details))
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(border(PINK))
                .title(Span::styled(
                    " THE HUNT ",
                    Style::new().fg(PINK).add_modifier(Modifier::BOLD),
                )),
        );
    frame.render_widget(details_widget, body[1]);

    frame.render_widget(
        Paragraph::new(hint_line(&[
            ("↑↓", "select", CYAN),
            ("1-9", "jump", CYAN),
            ("Enter", "choose cuisine", GREEN),
            ("q", "quit", DIM),
        ])),
        chunks[2],
    );
}

fn draw_location(
    frame: &mut Frame,
    area: ratatui::layout::Rect,
    category: &str,
    selected: usize,
    config: &Config,
) {
    let header_height = if area.height >= 24 { 4 } else { 2 };
    let chunks = Layout::vertical([
        Constraint::Length(header_height),
        Constraint::Min(12),
        Constraint::Length(1),
    ])
    .split(area);

    if header_height >= 4 {
        let lines = vec![
            Line::from(vec![
                Span::styled(
                    " HUNGRY ",
                    Style::new()
                        .fg(Color::Black)
                        .bg(GOLD)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("  ·  ", Style::new().fg(FAINT)),
                Span::styled(
                    format!("HUNTING {}", category.to_uppercase()),
                    Style::new().fg(ORANGE).add_modifier(Modifier::BOLD),
                ),
                Span::styled("  ·  choose delivery address", Style::new().fg(DIM)),
            ]),
            gradient_rule(area.width as usize),
            Line::raw(""),
        ];
        frame.render_widget(Paragraph::new(Text::from(lines)), chunks[0]);
    } else {
        let lines = vec![
            Line::from(vec![
                Span::styled(
                    " HUNGRY ",
                    Style::new()
                        .fg(Color::Black)
                        .bg(GOLD)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  HUNTING {}  ·  choose address", category.to_uppercase()),
                    Style::new().fg(ORANGE).add_modifier(Modifier::BOLD),
                ),
            ]),
            gradient_rule(area.width as usize),
        ];
        frame.render_widget(Paragraph::new(Text::from(lines)), chunks[0]);
    }

    let body = chunks[1];
    if config.locations.is_empty() {
        let body_block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(border(ORANGE))
            .title(Span::styled(
                " NO ADDRESSES CONFIGURED ",
                Style::new().fg(ORANGE).add_modifier(Modifier::BOLD),
            ));
        let body_inner = body_block.inner(body);
        frame.render_widget(body_block, body);
        let lines = vec![
            Line::from(Span::styled(
                "Hungry needs at least one delivery address.",
                Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
            )),
            Line::raw(""),
            Line::from(Span::styled(
                "Run ./setup.sh, or copy .env.example to .env and set:",
                Style::new().fg(DIM),
            )),
            Line::from(Span::styled(
                "  HUNGRY_HOME_LABEL=Home",
                Style::new().fg(CYAN),
            )),
            Line::from(Span::styled(
                "  HUNGRY_HOME_ADDRESS=123 Main St, Your City, ST 12345",
                Style::new().fg(CYAN),
            )),
            Line::from(Span::styled(
                "  HUNGRY_HOME_LAT=39.7817",
                Style::new().fg(CYAN),
            )),
            Line::from(Span::styled(
                "  HUNGRY_HOME_LNG=-89.6501",
                Style::new().fg(CYAN),
            )),
            Line::raw(""),
            Line::from(Span::styled(
                "Optionally configure a second address with HUNGRY_WORK_*.",
                Style::new().fg(DIM),
            )),
        ];
        frame.render_widget(
            Paragraph::new(Text::from(lines))
                .wrap(Wrap { trim: false })
                .block(Block::default()),
            body_inner,
        );
        frame.render_widget(
            Paragraph::new(hint_line(&[("Esc", "back", DIM), ("q", "quit", DIM)])),
            chunks[2],
        );
        return;
    }
    let selected = selected.min(config.locations.len().saturating_sub(1));
    let mut y = body.y;
    let card_height = 5u16.min((body.height.saturating_sub(3)) / 2).max(4);
    for (index, location) in config.locations.iter().enumerate() {
        if y + card_height > body.y + body.height {
            break;
        }
        let is_selected = index == selected;
        let area_card = ratatui::layout::Rect::new(body.x, y, body.width, card_height);
        let accent = if index == 0 { GREEN } else { ORANGE };
        let block = if is_selected {
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Double)
                .border_style(Style::new().fg(accent).bg(SELECT_BG))
                .style(Style::new().bg(SELECT_BG))
                .title(Span::styled(
                    format!(" {}  ·  SELECTED ", location.label.to_uppercase()),
                    Style::new()
                        .fg(accent)
                        .bg(SELECT_BG)
                        .add_modifier(Modifier::BOLD),
                ))
        } else {
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::new().fg(FAINT))
                .title(Span::styled(
                    format!(" {} ", location.label.to_uppercase()),
                    Style::new().fg(DIM),
                ))
        };
        let mut content = vec![Line::from(vec![
            Span::styled(
                format!(" {}  ", if is_selected { "▸" } else { " " }),
                Style::new().fg(accent),
            ),
            Span::styled(
                format!("{}  ", location.label.to_uppercase()),
                Style::new()
                    .fg(if is_selected { accent } else { TEXT })
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("delivery address", Style::new().fg(DIM)),
        ])];
        content.push(Line::from(Span::styled(
            format!("    {}", location.address),
            Style::new().fg(TEXT),
        )));
        content.push(Line::from(Span::styled(
            format!(
                "    geo {:.5}, {:.5}  ·  Uber Eats, Yelp & Reddit localized here  ·  tip $1.00",
                location.lat, location.lng
            ),
            Style::new().fg(DIM),
        )));
        let paragraph = Paragraph::new(Text::from(content))
            .wrap(Wrap { trim: false })
            .block(block);
        frame.render_widget(paragraph, area_card);
        y += card_height;
    }

    let info_y = y;
    if info_y < body.y + body.height {
        let info_area = ratatui::layout::Rect::new(
            body.x,
            info_y,
            body.width,
            (body.y + body.height).saturating_sub(info_y),
        );
        let info = vec![
            Line::raw(""),
            Line::from(vec![
                Span::styled("  Selected craving: ", Style::new().fg(DIM)),
                Span::styled(
                    category.to_string(),
                    Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![
                Span::styled("  Mode: ", Style::new().fg(DIM)),
                Span::styled("live Camoucat scraping", Style::new().fg(CYAN)),
                Span::styled("  ·  Model: ", Style::new().fg(DIM)),
                Span::styled(config.model.clone(), Style::new().fg(TEXT)),
            ]),
            Line::from(Span::styled(
                "  The agent will search Uber Eats, pull menus, read Yelp + Reddit reviews, check restaurant-listed prices, then rank exactly 10 dishes.",
                Style::new().fg(DIM),
            )),
        ];
        frame.render_widget(
            Paragraph::new(Text::from(info)).wrap(Wrap { trim: true }),
            info_area,
        );
    }

    frame.render_widget(
        Paragraph::new(hint_line(&[
            ("↑↓", "select address", CYAN),
            ("Enter", "start the hunt", GREEN),
            ("Esc", "back", DIM),
            ("q", "quit", DIM),
        ])),
        chunks[2],
    );
}

fn draw_hunting(frame: &mut Frame, area: ratatui::layout::Rect, hunting: &HuntingState) {
    let chunks = Layout::vertical([
        Constraint::Length(4),
        Constraint::Length(3),
        Constraint::Min(6),
        Constraint::Length(1),
    ])
    .split(area);

    let elapsed = hunting.started.elapsed().as_secs();
    let spinner = SPINNER[(hunting.started.elapsed().as_millis() / 90) as usize % SPINNER.len()];
    let header_lines = vec![
        Line::from(vec![
            Span::styled(
                " HUNGRY ",
                Style::new()
                    .fg(Color::Black)
                    .bg(GOLD)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ·  ", Style::new().fg(FAINT)),
            Span::styled(
                format!("HUNTING {}", hunting.category.to_uppercase()),
                Style::new().fg(ORANGE).add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ", Style::new()),
            Span::styled(
                spinner.to_string(),
                Style::new().fg(CYAN).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  {}  ", format_elapsed(elapsed)),
                Style::new().fg(DIM),
            ),
            Span::styled(
                "LIVE WEB",
                Style::new().fg(CYAN).add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                format!(" {} ", hunting.location.label.to_uppercase()),
                Style::new()
                    .fg(Color::Black)
                    .bg(if hunting.location.label == "Home" {
                        GREEN
                    } else {
                        ORANGE
                    })
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  {}  ", hunting.location.address),
                Style::new().fg(TEXT),
            ),
            Span::styled("tip $1.00 always", Style::new().fg(GREEN)),
        ]),
    ];
    frame.render_widget(
        Paragraph::new(Text::from(header_lines)).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(border(ORANGE)),
        ),
        chunks[0],
    );

    let stat_chunks = Layout::horizontal([
        Constraint::Percentage(25),
        Constraint::Percentage(25),
        Constraint::Percentage(25),
        Constraint::Percentage(25),
    ])
    .split(chunks[1]);
    let stat_items = [
        ("RESTAURANTS", hunting.stats.restaurants, ORANGE),
        ("MENU ITEMS", hunting.stats.items, GOLD),
        ("REVIEW SOURCES", hunting.stats.reviews, PINK),
        ("PRICE CHECKS", hunting.stats.price_checks, GREEN),
    ];
    for (index, (label, value, color)) in stat_items.iter().enumerate() {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(border(FAINT))
            .title(Span::styled(
                format!(" {label} "),
                Style::new().fg(*color).add_modifier(Modifier::BOLD),
            ));
        let paragraph = Paragraph::new(Line::from(Span::styled(
            format!("  {value}"),
            Style::new().fg(*color).add_modifier(Modifier::BOLD),
        )))
        .block(block);
        frame.render_widget(paragraph, stat_chunks[index]);
    }

    let feed_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(border(PURPLE))
        .title(Span::styled(
            " LIVE AGENT FEED ",
            Style::new().fg(PURPLE).add_modifier(Modifier::BOLD),
        ));
    let inner = feed_block.inner(chunks[2]);
    frame.render_widget(feed_block, chunks[2]);
    let max_rows = inner.height as usize;
    let width = inner.width as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();
    if hunting.activities.is_empty() {
        lines.push(Line::from(vec![
            Span::styled("  ◌ ", Style::new().fg(CYAN)),
            Span::styled(
                "Waking up the agent and scraper sidecar…",
                Style::new().fg(DIM),
            ),
        ]));
    } else {
        let skip = hunting.activities.len().saturating_sub(max_rows);
        for entry in hunting.activities.iter().skip(skip) {
            let (glyph, label, color) = match entry.kind {
                ActivityKind::Search => ("»", "SEARCH", CYAN),
                ActivityKind::Menu => ("▤", "MENU", GOLD),
                ActivityKind::Reviews => ("★", "REVIEWS", PINK),
                ActivityKind::Price => ("$", "PRICE", MINT),
                ActivityKind::Rank => ("#", "RANK", GOLD),
                ActivityKind::Info => ("·", "INFO", DIM),
                ActivityKind::Success => ("✓", "DONE", GREEN),
                ActivityKind::Error => ("!", "ERROR", RED),
            };
            let fixed = format!("  {} {:<7} ", entry.elapsed, label);
            let available = width.saturating_sub(fixed.chars().count() + 4).max(10);
            lines.push(Line::from(vec![
                Span::styled(format!("  {} ", entry.elapsed), Style::new().fg(FAINT)),
                Span::styled(
                    format!("{glyph} "),
                    Style::new().fg(color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{label:<7} "),
                    Style::new().fg(color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    truncate_chars(&entry.message, available),
                    Style::new().fg(if entry.kind == ActivityKind::Error {
                        RED
                    } else {
                        TEXT
                    }),
                ),
            ]));
        }
    }
    frame.render_widget(
        Paragraph::new(Text::from(lines)).wrap(Wrap { trim: false }),
        inner,
    );

    frame.render_widget(
        Paragraph::new(hint_line(&[
            ("Esc", "cancel hunt", DIM),
            ("q", "quit", DIM),
        ])),
        chunks[3],
    );
}

fn draw_results(
    frame: &mut Frame,
    area: ratatui::layout::Rect,
    result: &FinalResult,
    selected: usize,
    detail_scroll: u16,
    config: &Config,
) {
    let chunks = Layout::vertical([
        Constraint::Length(4),
        Constraint::Min(10),
        Constraint::Length(1),
    ])
    .split(area);

    let mut header_spans = vec![
        Span::styled(
            format!(" TOP {} ", result.options.len().min(10)),
            Style::new()
                .fg(Color::Black)
                .bg(GOLD)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  ·  ", Style::new().fg(FAINT)),
        Span::styled(
            result.category.to_uppercase(),
            Style::new().fg(ORANGE).add_modifier(Modifier::BOLD),
        ),
        Span::styled("  ·  ", Style::new().fg(FAINT)),
        Span::styled(
            format!("{}  ", result.location_label.to_uppercase()),
            Style::new()
                .fg(if result.location_label == "Home" {
                    GREEN
                } else {
                    ORANGE
                })
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(result.location_address.clone(), Style::new().fg(DIM)),
    ];
    if !result.warnings.is_empty() {
        header_spans.push(Span::styled(
            format!("  ·  {} note(s)", result.warnings.len()),
            Style::new().fg(GOLD),
        ));
    }
    let header_lines = vec![
        Line::from(header_spans),
        Line::from(Span::styled(
            truncate_chars(&result.summary, area.width.saturating_sub(4) as usize),
            Style::new().fg(TEXT),
        )),
    ];
    frame.render_widget(
        Paragraph::new(Text::from(header_lines)).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(border(GOLD)),
        ),
        chunks[0],
    );

    let body = Layout::horizontal([Constraint::Percentage(56), Constraint::Percentage(44)])
        .split(chunks[1]);
    let left_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(border(ORANGE))
        .title(Span::styled(
            " RANKED BY QUALITY ÷ DELIVERED COST ",
            Style::new().fg(ORANGE).add_modifier(Modifier::BOLD),
        ));
    let left_inner = left_block.inner(body[0]);
    frame.render_widget(left_block, body[0]);
    let left_width = left_inner.width as usize;
    let mut rows: Vec<Line<'static>> = Vec::new();
    for (index, option) in result.options.iter().enumerate() {
        let is_selected = index == selected;
        let rank_color = rank_color(option.rank);
        let name = format!("{} — {}", option.restaurant, option.dish);
        let fixed_right = format!(
            " ${:<6.2} Q{:<4.1} {:.3}",
            option.total, option.quality_score, option.quality_per_dollar
        );
        let left_budget = left_width
            .saturating_sub(fixed_right.chars().count() + 8)
            .max(12);
        let left_text = format!("#{:<2} {}", option.rank, truncate_chars(&name, left_budget));
        let left_padded = pad_to(
            left_text,
            left_width.saturating_sub(fixed_right.chars().count()),
        );
        if is_selected {
            rows.push(Line::from(vec![
                Span::styled(
                    left_padded,
                    Style::new()
                        .fg(Color::Black)
                        .bg(GOLD)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    fixed_right,
                    Style::new()
                        .fg(Color::Black)
                        .bg(GOLD)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
        } else {
            rows.push(Line::from(vec![
                Span::styled(
                    format!("#{:<2} ", option.rank),
                    Style::new().fg(rank_color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    pad_to(truncate_chars(&name, left_budget), left_budget),
                    Style::new().fg(TEXT),
                ),
                Span::styled(
                    format!(" ${:<6.2}", option.total),
                    Style::new().fg(GREEN).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!(" Q{:<4.1}", option.quality_score),
                    Style::new().fg(CYAN),
                ),
                Span::styled(
                    format!(" {:.3}", option.quality_per_dollar),
                    Style::new().fg(PINK),
                ),
            ]));
        }
    }
    frame.render_widget(Paragraph::new(Text::from(rows)), left_inner);

    let option = result
        .options
        .get(selected.min(result.options.len().saturating_sub(1)));
    let detail_color = option.map(|o| rank_color(o.rank)).unwrap_or(CYAN);
    let detail_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(border(detail_color))
        .title(Span::styled(
            option
                .map(|o| format!(" #{} · DETAILS ", o.rank))
                .unwrap_or_else(|| " DETAILS ".to_string()),
            Style::new().fg(detail_color).add_modifier(Modifier::BOLD),
        ));
    let detail_inner = detail_block.inner(body[1]);
    frame.render_widget(detail_block, body[1]);

    if let Some(option) = option {
        let lines = detail_lines(option, config);
        let paragraph = Paragraph::new(Text::from(lines))
            .wrap(Wrap { trim: false })
            .scroll((detail_scroll, 0));
        frame.render_widget(paragraph, detail_inner);
    }

    frame.render_widget(
        Paragraph::new(hint_line(&[
            ("↑↓", "select", CYAN),
            ("Enter", "verify prices & order", GREEN),
            ("PgUp/PgDn", "scroll details", CYAN),
            ("o", "open link", GOLD),
            ("n", "new hunt", GREEN),
            ("q", "quit", DIM),
        ])),
        chunks[2],
    );
}

fn detail_lines(option: &RankedOption, config: &Config) -> Vec<Line<'static>> {
    let accent = rank_color(option.rank);
    let mut lines: Vec<Line<'static>> = Vec::new();
    lines.push(Line::from(Span::styled(
        option.restaurant.clone(),
        Style::new().fg(accent).add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(vec![
        Span::styled(
            option.dish.clone(),
            Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("   ${:.2} delivered", option.total),
            Style::new().fg(GREEN).add_modifier(Modifier::BOLD),
        ),
    ]));
    if let Some(description) = option
        .description
        .as_deref()
        .filter(|d| !d.trim().is_empty())
    {
        lines.push(Line::from(Span::styled(
            truncate_chars(description, 220),
            Style::new().fg(DIM),
        )));
    }
    let filled = (option.quality_score.round() as usize).clamp(0, 10);
    let bar_color = quality_color(option.quality_score);
    lines.push(Line::from(vec![
        Span::styled("QUALITY ", Style::new().fg(DIM)),
        Span::styled(
            format!("{:.1}/10 ", option.quality_score),
            Style::new().fg(bar_color).add_modifier(Modifier::BOLD),
        ),
        Span::styled("█".repeat(filled), Style::new().fg(bar_color)),
        Span::styled("░".repeat(10 - filled), Style::new().fg(FAINT)),
        Span::styled(
            format!(
                "  value index {:.0}  ·  {:.3} Q/$",
                option.value_index, option.quality_per_dollar
            ),
            Style::new().fg(CYAN),
        ),
    ]));
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        "WHY IT RANKS",
        Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(Span::styled(
        format!("  {}", option.why),
        Style::new().fg(TEXT),
    )));
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        "PRICE CHECK · UBER EATS VS RESTAURANT",
        Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(vec![
        Span::styled("  Uber Eats advertised: ", Style::new().fg(DIM)),
        Span::styled(
            format!("${:.2}", option.advertised_price),
            Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
        ),
    ]));
    match (option.actual_price, option.price_markup_pct) {
        (Some(actual), Some(markup)) => {
            let (text, color) = if markup > 5.0 {
                (format!("${actual:.2}  (+{markup:.1}% markup)"), RED)
            } else if markup < -5.0 {
                (
                    format!("${actual:.2}  ({markup:.1}% cheaper than app)"),
                    GREEN,
                )
            } else {
                (format!("${actual:.2}  (matches app price)"), GREEN)
            };
            lines.push(Line::from(vec![
                Span::styled("  Restaurant's own listed: ", Style::new().fg(DIM)),
                Span::styled(text, Style::new().fg(color).add_modifier(Modifier::BOLD)),
            ]));
            if let Some(source) = option.actual_price_source.as_deref() {
                lines.push(Line::from(Span::styled(
                    format!("    source: {}", truncate_chars(source, 62)),
                    Style::new().fg(FAINT),
                )));
            }
        }
        _ => lines.push(Line::from(Span::styled(
            "  Restaurant's own listed: not verified",
            Style::new().fg(DIM),
        ))),
    }
    lines.push(Line::from(vec![
        Span::styled("  Delivery fee: ", Style::new().fg(DIM)),
        Span::styled(
            format!("${:.2}", option.delivery_fee),
            Style::new().fg(TEXT),
        ),
        Span::styled("  ·  Tax: ", Style::new().fg(DIM)),
        Span::styled(
            format!("${:.2} ({:.2}%)", option.tax, config.tax_pct),
            Style::new().fg(TEXT),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled("  Service fee: ", Style::new().fg(DIM)),
        Span::styled(
            format!(
                "${:.2} ({:.2}%)",
                option.service_fee, config.service_fee_pct
            ),
            Style::new().fg(TEXT),
        ),
        Span::styled("  ·  Driver tip: ", Style::new().fg(DIM)),
        Span::styled("$1.00", Style::new().fg(GOLD).add_modifier(Modifier::BOLD)),
    ]));
    lines.push(Line::from(vec![
        Span::styled(
            "  DELIVERED TOTAL: ",
            Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("${:.2}", option.total),
            Style::new().fg(GREEN).add_modifier(Modifier::BOLD),
        ),
    ]));
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        "WHAT DINERS SAY",
        Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(Span::styled(
        format!("  {}", option.review_summary),
        Style::new().fg(TEXT),
    )));
    let mut signals: Vec<Span<'static>> = Vec::new();
    if let Some(rating) = option.yelp_rating {
        let count = option
            .yelp_review_count
            .map(|c| format!(" ({c} reviews)"))
            .unwrap_or_default();
        signals.push(Span::styled(
            format!("  Yelp {rating:.1}★{count}"),
            Style::new().fg(PINK),
        ));
    }
    if let Some(rating) = option.platform_rating {
        signals.push(Span::styled(
            format!("  ·  Uber Eats {rating:.1}★"),
            Style::new().fg(ORANGE),
        ));
    }
    if let Some(quality) = option.reddit_quality {
        signals.push(Span::styled(
            format!("  ·  Reddit quality {quality:.1}/10"),
            Style::new().fg(CYAN),
        ));
    }
    if !signals.is_empty() {
        lines.push(Line::from(signals));
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        "DEAL NOTES",
        Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
    )));
    for note in &option.deal_notes {
        let color = if note.contains("markup") && note.contains('+') {
            RED
        } else if note.contains("below") || note.contains("matches") {
            GREEN
        } else if note.contains("not verified") {
            DIM
        } else {
            CYAN
        };
        lines.push(Line::from(vec![
            Span::styled("  ▸ ", Style::new().fg(color)),
            Span::styled(note.clone(), Style::new().fg(color)),
        ]));
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        "SOURCES",
        Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
    )));
    if !option.restaurant_url.trim().is_empty() {
        lines.push(Line::from(Span::styled(
            format!(
                "  Uber Eats: {}",
                truncate_chars(&option.restaurant_url, 66)
            ),
            Style::new().fg(CYAN),
        )));
    }
    if let Some(source) = option.actual_price_source.as_deref() {
        lines.push(Line::from(Span::styled(
            format!("  Menu: {}", truncate_chars(source, 72)),
            Style::new().fg(DIM),
        )));
    }
    lines
}

async fn fetch_live_price_check(
    scraper: &ScraperClient,
    params: serde_json::Value,
) -> Result<LivePriceCheck, String> {
    let value = scraper
        .call("verify_price", params)
        .await
        .map_err(|error| format!("{error:#}"))?;
    serde_json::from_value(value)
        .map_err(|error| format!("Invalid live price check response: {error}"))
}

async fn fetch_start_order(
    scraper: &ScraperClient,
    params: serde_json::Value,
) -> Result<OrderOutcome, String> {
    let value = scraper
        .call("start_order", params)
        .await
        .map_err(|error| format!("{error:#}"))?;
    serde_json::from_value(value).map_err(|error| format!("Invalid order response: {error}"))
}

async fn fetch_order_status(scraper: &ScraperClient) -> Result<OrderOutcome, String> {
    let value = scraper
        .call("order_status", serde_json::json!({}))
        .await
        .map_err(|error| format!("{error:#}"))?;
    serde_json::from_value(value).map_err(|error| format!("Invalid order status response: {error}"))
}

fn shutdown_scraper(scraper: Arc<ScraperClient>) {
    tokio::spawn(async move {
        scraper.shutdown().await;
    });
}

async fn call_login_start(
    scraper: &ScraperClient,
    params: serde_json::Value,
) -> Result<LoginState, String> {
    let value = scraper
        .call("login_start", params)
        .await
        .map_err(|error| format!("{error:#}"))?;
    serde_json::from_value(value).map_err(|error| format!("Invalid login response: {error}"))
}

async fn call_login_status(scraper: &ScraperClient) -> Result<LoginState, String> {
    let value = scraper
        .call("login_status", serde_json::json!({}))
        .await
        .map_err(|error| format!("{error:#}"))?;
    serde_json::from_value(value).map_err(|error| format!("Invalid login status: {error}"))
}

async fn sign_in_and_retry(
    scraper: &ScraperClient,
    login_params: serde_json::Value,
    order_params: serde_json::Value,
    tx: &Sender<OrderEvent>,
) -> Result<OrderOutcome, String> {
    let _ = tx.send(OrderEvent::Stage(
        "Opening the one-time Uber Eats sign-in window…".to_string(),
    ));
    let start = call_login_start(scraper, login_params).await?;
    if !start.logged_in {
        if start.status == "error" {
            return Err(start.message);
        }
        let _ = tx.send(OrderEvent::Stage(
            "Sign-in window opened. Complete Uber Eats sign-in there; Hungry detects it, verifies the session, closes the window, and continues automatically…".to_string(),
        ));
        let deadline = Instant::now() + Duration::from_secs(360);
        loop {
            if Instant::now() >= deadline {
                let _ = scraper.call("login_cancel", serde_json::json!({})).await;
                return Err("Timed out waiting for Uber Eats sign-in (6 minutes).".to_string());
            }
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let state = call_login_status(scraper).await?;
            if state.logged_in {
                break;
            }
            match state.status.as_str() {
                "waiting" => {
                    if !state.message.is_empty() {
                        let _ = tx.send(OrderEvent::Stage(state.message));
                    }
                }
                "window_closed" | "verify_failed" | "error" | "not_started" => {
                    return Err(if state.message.is_empty() {
                        "Uber Eats sign-in did not complete.".to_string()
                    } else {
                        state.message
                    });
                }
                _ => {
                    if !state.message.is_empty() {
                        let _ = tx.send(OrderEvent::Stage(state.message));
                    }
                }
            }
        }
    }
    let _ = tx.send(OrderEvent::Stage(
        "Signed in and verified. Retrying your order headlessly…".to_string(),
    ));
    fetch_start_order(scraper, order_params).await
}

fn begin_sign_in(order: &mut OrderStatusState, locations: &[Location]) {
    let Some(params) = build_order_params(&order.result, order.selected, locations) else {
        return;
    };
    let Some(location) = locations
        .iter()
        .find(|loc| {
            loc.label == order.result.location_label || loc.address == order.result.location_address
        })
        .or_else(|| locations.first())
        .cloned()
    else {
        return;
    };
    order.pending = true;
    order.signing_in = true;
    order.outcome = None;
    order.error = None;
    order.started = Instant::now();
    order.stage = "Opening the one-time Uber Eats sign-in window…".to_string();
    let scraper = Arc::clone(&order.scraper);
    let tx = order.tx.clone();
    let login_params = serde_json::json!({
        "location": location.address,
        "lat": location.lat,
        "lng": location.lng,
    });
    tokio::spawn(async move {
        match sign_in_and_retry(&scraper, login_params, params, &tx).await {
            Ok(outcome) => {
                let _ = tx.send(OrderEvent::Outcome(Ok(outcome)));
            }
            Err(message) => {
                let _ = tx.send(OrderEvent::Outcome(Err(message)));
            }
        }
    });
}

fn build_order_params(
    result: &FinalResult,
    selected: usize,
    locations: &[Location],
) -> Option<serde_json::Value> {
    let option = result.options.get(selected)?;
    let location = locations
        .iter()
        .find(|loc| loc.label == result.location_label || loc.address == result.location_address)
        .or_else(|| locations.first())?
        .clone();
    Some(serde_json::json!({
        "restaurant": option.restaurant,
        "dish": option.dish,
        "item_id": option.item_id,
        "restaurant_url": option.restaurant_url,
        "price": option.advertised_price,
        "total": option.total,
        "location": location.address,
        "lat": location.lat,
        "lng": location.lng,
    }))
}

fn copy_to_clipboard(text: &str) {
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("pbcopy");
        command.stdin(Stdio::piped());
        command
    };
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = std::process::Command::new("clip");
        command.stdin(Stdio::piped());
        command
    };
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let mut command = {
        let mut command = std::process::Command::new("xclip");
        command.args(["-selection", "clipboard"]);
        command.stdin(Stdio::piped());
        command
    };
    if let Ok(mut child) = command.stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
    }
}

fn spinner_frame(elapsed: Duration) -> &'static str {
    SPINNER[(elapsed.as_millis() / 90) as usize % SPINNER.len()]
}

fn order_status_badge(status: &str) -> (&'static str, Color) {
    match status {
        "order_placed" => (" ORDER PLACED ", GREEN),
        "sign_in_required" => (" SIGN-IN REQUIRED ", GOLD),
        "payment_required" => (" PAYMENT METHOD NEEDED ", ORANGE),
        "checkout_open" => (" CHECKOUT OPEN ", GOLD),
        "place_order_unconfirmed" => (" ORDER UNCONFIRMED ", GOLD),
        "order_failed" => (" ORDER FAILED ", RED),
        "cart_ready" => (" IN CART ", CYAN),
        "item_not_found" => (" DISH NOT FOUND AUTOMATICALLY ", ORANGE),
        "cart_not_updated" => (" CART NOT UPDATED ", ORANGE),
        "store_open" => (" STORE OPEN ", ORANGE),
        "browser_closed" => (" SESSION CLOSED ", RED),
        "error" => (" ERROR ", RED),
        _ => (" ORDER STATUS ", DIM),
    }
}

fn draw_confirm_order(
    frame: &mut Frame,
    area: ratatui::layout::Rect,
    confirm: &ConfirmOrderState,
    config: &Config,
) {
    let Some(option) = confirm.result.options.get(confirm.selected) else {
        return;
    };
    let chunks = Layout::vertical([
        Constraint::Length(4),
        Constraint::Min(10),
        Constraint::Length(1),
    ])
    .split(area);
    let accent = rank_color(option.rank);

    let header_lines = vec![
        Line::from(vec![
            Span::styled(
                " CONFIRM ORDER ",
                Style::new().fg(DARK).bg(GOLD).add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ·  ", Style::new().fg(FAINT)),
            Span::styled(
                format!("{} — {}", option.restaurant, option.dish),
                Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(
            "Check the delivered total, then choose No or Yes. The default is No.",
            Style::new().fg(DIM),
        )),
    ];
    frame.render_widget(
        Paragraph::new(Text::from(header_lines)).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(border(GOLD)),
        ),
        chunks[0],
    );

    let mut lines: Vec<Line<'static>> = Vec::new();
    lines.push(Line::from(Span::styled(
        option.restaurant.clone(),
        Style::new().fg(accent).add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(vec![
        Span::styled(
            option.dish.clone(),
            Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("   ${:.2} delivered", option.total),
            Style::new().fg(GREEN).add_modifier(Modifier::BOLD),
        ),
    ]));
    if let Some(description) = option
        .description
        .as_deref()
        .filter(|description| !description.trim().is_empty())
    {
        lines.push(Line::from(Span::styled(
            truncate_chars(description, 200),
            Style::new().fg(DIM),
        )));
    }
    lines.push(Line::raw(""));
    match &confirm.verification {
        Some(Ok(check)) if check.found => {
            let live_price = check.advertised_price.unwrap_or(option.advertised_price);
            let changed = check.price_changed && check.cached_price.is_some();
            if changed {
                let cached = check.cached_price.unwrap_or(option.advertised_price);
                lines.push(Line::from(vec![
                    Span::styled("● ", Style::new().fg(GOLD)),
                    Span::styled(
                        format!("LIVE CHECK: Uber Eats price is now ${live_price:.2} (was ${cached:.2} from cache)"),
                        Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
                    ),
                ]));
            } else {
                lines.push(Line::from(vec![
                    Span::styled("● ", Style::new().fg(GREEN)),
                    Span::styled(
                        format!("LIVE CHECK: Uber Eats price ${live_price:.2} verified just now"),
                        Style::new().fg(GREEN).add_modifier(Modifier::BOLD),
                    ),
                ]));
            }
            if let Some(actual) = check.actual_price {
                lines.push(Line::from(Span::styled(
                    format!("  Restaurant listed price rechecked live: ${actual:.2}"),
                    Style::new().fg(CYAN),
                )));
            } else if check.actual_price_checked {
                lines.push(Line::from(Span::styled(
                    "  Restaurant listed price: not verified live (using cached / unverified evidence)",
                    Style::new().fg(DIM),
                )));
            }
            if let Some(note) = check.note.as_deref().filter(|note| !note.trim().is_empty()) {
                lines.push(Line::from(Span::styled(
                    format!("  Note: {}", truncate_chars(note, 160)),
                    Style::new().fg(DIM),
                )));
            }
        }
        Some(Ok(check)) => {
            let note = check.note.as_deref().unwrap_or(
                "Item was not found on the live Uber Eats menu; showing the cached price.",
            );
            lines.push(Line::from(vec![
                Span::styled("! ", Style::new().fg(ORANGE)),
                Span::styled(
                    format!("LIVE CHECK INCOMPLETE: {note}"),
                    Style::new().fg(ORANGE),
                ),
            ]));
        }
        Some(Err(error)) => {
            lines.push(Line::from(vec![
                Span::styled("! ", Style::new().fg(ORANGE)),
                Span::styled(
                    format!("Live price check failed; showing cached price: {error}"),
                    Style::new().fg(ORANGE),
                ),
            ]));
        }
        None => {}
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        "DELIVER TO",
        Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(vec![
        Span::styled(
            format!(" {} ", confirm.result.location_label.to_uppercase()),
            Style::new()
                .fg(Color::Black)
                .bg(if confirm.result.location_label == "Home" {
                    GREEN
                } else {
                    ORANGE
                })
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  {}", confirm.result.location_address),
            Style::new().fg(TEXT),
        ),
    ]));
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        "PRICE BREAKDOWN",
        Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(vec![
        Span::styled("  Uber Eats advertised: ", Style::new().fg(DIM)),
        Span::styled(
            format!("${:.2}", option.advertised_price),
            Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
        ),
    ]));
    match (option.actual_price, option.price_markup_pct) {
        (Some(actual), Some(markup)) if markup > 5.0 => lines.push(Line::from(vec![
            Span::styled("  Restaurant's own listed: ", Style::new().fg(DIM)),
            Span::styled(
                format!("${actual:.2}  (+{markup:.1}% Uber Eats markup)"),
                Style::new().fg(RED).add_modifier(Modifier::BOLD),
            ),
        ])),
        (Some(actual), Some(markup)) => lines.push(Line::from(vec![
            Span::styled("  Restaurant's own listed: ", Style::new().fg(DIM)),
            Span::styled(
                format!("${actual:.2}  ({markup:+.1}% vs app price)"),
                Style::new().fg(GREEN),
            ),
        ])),
        _ => lines.push(Line::from(Span::styled(
            "  Restaurant's own listed price: not verified",
            Style::new().fg(DIM),
        ))),
    }
    lines.push(Line::from(vec![
        Span::styled("  Delivery fee: ", Style::new().fg(DIM)),
        Span::styled(
            format!("${:.2}", option.delivery_fee),
            Style::new().fg(TEXT),
        ),
        Span::styled("  ·  Tax: ", Style::new().fg(DIM)),
        Span::styled(
            format!("${:.2} ({:.2}%)", option.tax, config.tax_pct),
            Style::new().fg(TEXT),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled("  Service fee: ", Style::new().fg(DIM)),
        Span::styled(
            format!(
                "${:.2} ({:.2}%)",
                option.service_fee, config.service_fee_pct
            ),
            Style::new().fg(TEXT),
        ),
        Span::styled("  ·  Driver tip: ", Style::new().fg(DIM)),
        Span::styled("$1.00", Style::new().fg(GOLD).add_modifier(Modifier::BOLD)),
    ]));
    lines.push(Line::from(vec![
        Span::styled(
            "  DELIVERED TOTAL: ",
            Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("${:.2}", option.total),
            Style::new().fg(GREEN).add_modifier(Modifier::BOLD),
        ),
    ]));
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        "WHAT HAPPENS WHEN YOU CONFIRM",
        Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(Span::styled(
        "  1  Hungry drives Uber Eats in a private headless browser — no window pops up",
        Style::new().fg(TEXT),
    )));
    lines.push(Line::from(Span::styled(
        "  2  Adds this dish to your Uber Eats cart and opens checkout",
        Style::new().fg(TEXT),
    )));
    lines.push(Line::from(Span::styled(
        "  3  Tries to set the driver tip to $1.00, then presses Place order for you",
        Style::new().fg(TEXT),
    )));
    lines.push(Line::from(Span::styled(
        "  4  Uses your saved Uber Eats sign-in and saved payment method; stops if either is missing",
        Style::new().fg(TEXT),
    )));
    lines.push(Line::from(Span::styled(
        "  Estimated total — Uber Eats checkout may differ slightly (fees, promos, tax).",
        Style::new().fg(DIM),
    )));
    lines.push(Line::raw(""));

    let cancel_style = if confirm.choice == OrderChoice::Cancel {
        Style::new().fg(DARK).bg(GOLD).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(DIM)
    };
    let place_style = if confirm.choice == OrderChoice::Place {
        Style::new().fg(DARK).bg(GREEN).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(DIM)
    };
    lines.push(Line::from(vec![
        Span::styled("  [ No, go back ]", cancel_style),
        Span::styled("        ", Style::new()),
        Span::styled("  [ Yes, continue to Uber Eats checkout ]", place_style),
    ]));

    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .wrap(Wrap { trim: false })
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(border(GOLD))
                    .title(Span::styled(
                        " REVIEW YOUR ORDER ",
                        Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
                    )),
            ),
        chunks[1],
    );
    frame.render_widget(
        Paragraph::new(hint_line(&[
            ("←/→", "choose", CYAN),
            ("Enter", "confirm choice", GREEN),
            ("Esc", "back", DIM),
            ("q", "quit", DIM),
        ])),
        chunks[2],
    );
}

fn draw_verifying(frame: &mut Frame, area: ratatui::layout::Rect, verify: &VerifyingState) {
    let chunks = Layout::vertical([
        Constraint::Length(4),
        Constraint::Min(10),
        Constraint::Length(1),
    ])
    .split(area);
    let option = verify.result.options.get(verify.selected);
    let (restaurant, dish) = option
        .map(|option| (option.restaurant.clone(), option.dish.clone()))
        .unwrap_or_else(|| (String::new(), String::new()));
    let header_lines = vec![
        Line::from(vec![
            Span::styled(
                " LIVE PRICE CHECK ",
                Style::new().fg(DARK).bg(GOLD).add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ·  ", Style::new().fg(FAINT)),
            Span::styled(
                format!("{restaurant} — {dish}"),
                Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(
            "Bypassing the 30-day cache to recheck current prices before you confirm.",
            Style::new().fg(DIM),
        )),
    ];
    frame.render_widget(
        Paragraph::new(Text::from(header_lines)).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(border(GOLD)),
        ),
        chunks[0],
    );

    let spinner = spinner_frame(verify.started.elapsed());
    let mut lines: Vec<Line<'static>> = vec![
        Line::from(vec![
            Span::styled(
                format!("  {spinner}  "),
                Style::new().fg(CYAN).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "Rechecking live Uber Eats price and the restaurant's own menu…",
                Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::raw(""),
    ];
    if let Some(option) = option {
        lines.push(Line::from(vec![
            Span::styled("  Cached figure: ", Style::new().fg(DIM)),
            Span::styled(
                format!("${:.2} on Uber Eats", option.advertised_price),
                Style::new().fg(TEXT),
            ),
            Span::styled("  ·  ", Style::new().fg(FAINT)),
            Span::styled(
                format!("${:.2} delivered", option.total),
                Style::new().fg(GREEN),
            ),
        ]));
        lines.push(Line::raw(""));
    }
    lines.push(Line::from(Span::styled(
        "  Restaurants, menus and reviews are cached for 30 days to keep hunts snappy. This step forces a fresh Uber Eats store-page fetch (and updates the menu cache) plus a fresh restaurant listed-price lookup.",
        Style::new().fg(TEXT),
    )));
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        "  This usually takes 20–45 seconds. Press Esc to cancel and go back to the Top 10.",
        Style::new().fg(DIM),
    )));
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .wrap(Wrap { trim: false })
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(border(CYAN))
                    .title(Span::styled(
                        " RECHECKING LIVE PRICES ",
                        Style::new().fg(CYAN).add_modifier(Modifier::BOLD),
                    )),
            ),
        chunks[1],
    );
    frame.render_widget(
        Paragraph::new(hint_line(&[("Esc", "cancel", DIM), ("q", "quit", DIM)])),
        chunks[2],
    );
}

fn draw_order_status(frame: &mut Frame, area: ratatui::layout::Rect, order: &OrderStatusState) {
    let chunks = Layout::vertical([
        Constraint::Length(4),
        Constraint::Min(10),
        Constraint::Length(1),
    ])
    .split(area);
    let option = order.result.options.get(order.selected);
    let (restaurant, dish) = option
        .map(|option| (option.restaurant.clone(), option.dish.clone()))
        .unwrap_or_else(|| (String::new(), String::new()));

    let header_lines = vec![
        Line::from(vec![
            Span::styled(
                " ORDER HANDOFF ",
                Style::new().fg(DARK).bg(GOLD).add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ·  ", Style::new().fg(FAINT)),
            Span::styled(
                format!("{restaurant} — {dish}"),
                Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                format!(
                    " {}  {}  ",
                    order.result.location_label.to_uppercase(),
                    order.result.location_address
                ),
                Style::new().fg(DIM),
            ),
            Span::styled(
                "· Headless agent checkout — no browser window pops up",
                Style::new().fg(GREEN),
            ),
        ]),
    ];
    frame.render_widget(
        Paragraph::new(Text::from(header_lines)).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(border(GOLD)),
        ),
        chunks[0],
    );

    let status_key = order
        .outcome
        .as_ref()
        .map(|outcome| outcome.status.as_str())
        .unwrap_or("");
    let (_, panel_color) = order_status_badge(status_key);
    let panel_color = if order.error.is_some() {
        RED
    } else {
        panel_color
    };

    let mut lines: Vec<Line<'static>> = Vec::new();
    if let Some(error) = order.error.as_deref() {
        lines.push(Line::from(Span::styled(
            "Order request failed",
            Style::new().fg(RED).add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled(
            error.to_string(),
            Style::new().fg(TEXT),
        )));
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled(
            "Press r to retry the status check, or Esc to go back to the results.",
            Style::new().fg(DIM),
        )));
    } else if let Some(outcome) = order.outcome.as_ref() {
        let (badge, color) = order_status_badge(&outcome.status);
        lines.push(Line::from(vec![
            Span::styled(
                badge,
                Style::new().fg(DARK).bg(color).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  Uber Eats: {}", outcome.status.replace('_', " ")),
                Style::new().fg(DIM),
            ),
        ]));
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled(
            outcome.message.clone(),
            Style::new().fg(TEXT),
        )));
        let url = outcome
            .url
            .clone()
            .filter(|url| !url.trim().is_empty())
            .or_else(|| option.map(|option| option.restaurant_url.clone()));
        if let Some(url) = url.as_deref().filter(|url| !url.trim().is_empty()) {
            lines.push(Line::raw(""));
            lines.push(Line::from(Span::styled(
                "LINK",
                Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(Span::styled(
                truncate_chars(url, 170),
                Style::new().fg(CYAN),
            )));
            lines.push(Line::from(Span::styled(
                "Press o to open it in your default browser, or c to copy the link.",
                Style::new().fg(DIM),
            )));
        }
        lines.push(Line::raw(""));
        let hint = match outcome.status.as_str() {
            "order_placed" => {
                "Order confirmed on Uber Eats. Press o to open the order link, or Esc to go back to the results."
            }
            "sign_in_required" => {
                "Press Enter or l to sign in once — a one-time Camoucat window opens for Uber Eats sign-in. Hungry auto-detects completion, proves the saved session with a fresh headless browser, closes the window, and retries this order automatically. (CLI alternative: `hungry login`.)"
            }
            "payment_required" => {
                "Add a default payment method to your Uber Eats account once, then try again. Hungry will not ask for or invent card details."
            }
            "checkout_open" => {
                "Reached Uber Eats checkout but could not complete the final placement automatically. Press r to recheck, o to open the link, or Esc to go back."
            }
            "place_order_unconfirmed" => {
                "Place order was clicked but confirmation was not visible yet. Check your Uber Eats Orders, press r to recheck, or o to open the order page."
            }
            "order_failed" => {
                "Uber Eats rejected or failed the order. Fix the issue on your Uber Eats account (payment method, store availability) and try again."
            }
            "cart_ready" | "item_not_found" | "cart_not_updated" | "store_open" => {
                "Uber Eats did not expose the expected item or cart step automatically. Press r to recheck, or Esc to choose another dish and try again."
            }
            "browser_closed" => {
                "The headless order session ended. Esc back and confirm the dish again to restart it."
            }
            _ => "Press r to recheck, or Esc to go back to the results.",
        };
        lines.push(Line::from(Span::styled(hint, Style::new().fg(GOLD))));
    } else {
        let spinner = spinner_frame(order.started.elapsed());
        let heading = if order.signing_in {
            "Waiting for one-time Uber Eats sign-in…"
        } else {
            "Agent is completing your order on Uber Eats (headless)…"
        };
        let note = if order.signing_in {
            "A visible Camoucat Firefox window is open only for this one-time sign-in. Hungry checks it automatically; once sign-in is detected it verifies the saved session in a fresh headless browser, closes the window, and retries your order."
        } else {
            "No browser window is opened. The agent is adding the dish to your Uber Eats cart, opening checkout, and pressing Place order using the saved sign-in and payment method in Hungry's private profile."
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {spinner}  "),
                Style::new().fg(CYAN).add_modifier(Modifier::BOLD),
            ),
            Span::styled(heading, Style::new().fg(TEXT).add_modifier(Modifier::BOLD)),
        ]));
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled(
            order.stage.clone(),
            Style::new().fg(TEXT),
        )));
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled(note, Style::new().fg(DIM))));
    }

    if order.outcome.is_some() || order.error.is_some() {
        lines.push(Line::raw(""));
        let footer = if order.pending {
            format!(
                "{}  Checking order status…",
                spinner_frame(order.started.elapsed())
            )
        } else if status_key == "order_placed" {
            "Order placed · press o to open the link for tracking".to_string()
        } else {
            "r recheck status · Esc back to results".to_string()
        };
        lines.push(Line::from(Span::styled(footer, Style::new().fg(FAINT))));
    }

    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .wrap(Wrap { trim: false })
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(border(panel_color))
                    .title(Span::styled(
                        " UBER EATS CHECKOUT ",
                        Style::new().fg(panel_color).add_modifier(Modifier::BOLD),
                    )),
            ),
        chunks[1],
    );
    let sign_in_offered = order
        .outcome
        .as_ref()
        .is_some_and(|outcome| outcome.status == "sign_in_required")
        && !order.pending;
    let mut hints: Vec<(&str, &str, Color)> = Vec::new();
    if sign_in_offered {
        hints.push(("Enter/l", "sign in once", GREEN));
    }
    hints.extend([
        ("r", "recheck", CYAN),
        ("o", "open link", GOLD),
        ("c", "copy link", CYAN),
        ("Esc", "back to results", DIM),
        ("q", "quit", DIM),
    ]);
    frame.render_widget(Paragraph::new(hint_line(&hints)), chunks[2]);
}

fn draw_error(frame: &mut Frame, area: ratatui::layout::Rect, error_state: &ErrorState) {
    let chunks = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(8),
        Constraint::Length(1),
    ])
    .split(area);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                " HUNT INTERRUPTED ",
                Style::new()
                    .fg(Color::Black)
                    .bg(RED)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    "  {}  ·  {}",
                    error_state.category.to_uppercase(),
                    error_state
                        .location
                        .as_ref()
                        .map(|loc| format!("{} · {}", loc.label, loc.address))
                        .unwrap_or_else(|| "no location".to_string())
                ),
                Style::new().fg(TEXT),
            ),
        ]))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(border(RED)),
        ),
        chunks[0],
    );

    let body = vec![
        Line::from(Span::styled(
            "The hunt did not finish.",
            Style::new().fg(RED).add_modifier(Modifier::BOLD),
        )),
        Line::raw(""),
        Line::from(Span::styled(
            error_state.message.clone(),
            Style::new().fg(TEXT),
        )),
        Line::raw(""),
        Line::from(Span::styled(
            "Checklist:",
            Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            "  ·  OPENROUTER_API_KEY is set in .env (or your shell)",
            Style::new().fg(DIM),
        )),
        Line::from(Span::styled(
            "  ·  Python scraper is synced: uv sync --project scraper",
            Style::new().fg(DIM),
        )),
        Line::from(Span::styled(
            "  ·  Live mode needs a network connection and the Camoucat browser",
            Style::new().fg(DIM),
        )),
    ];
    frame.render_widget(
        Paragraph::new(Text::from(body))
            .wrap(Wrap { trim: false })
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(border(RED))
                    .title(Span::styled(
                        " WHAT HAPPENED ",
                        Style::new().fg(RED).add_modifier(Modifier::BOLD),
                    )),
            ),
        chunks[1],
    );

    frame.render_widget(
        Paragraph::new(hint_line(&[
            ("Enter", "retry", GREEN),
            ("Esc", "back to menu", CYAN),
            ("q", "quit", DIM),
        ])),
        chunks[2],
    );
}

fn draw_too_small(frame: &mut Frame, area: ratatui::layout::Rect) {
    let lines = vec![
        Line::from(Span::styled(
            "HUNGRY",
            Style::new().fg(GOLD).add_modifier(Modifier::BOLD),
        )),
        Line::raw(""),
        Line::from(Span::styled(
            format!(
                "Terminal is {}×{}. Resize to at least 76×20.",
                area.width, area.height
            ),
            Style::new().fg(TEXT),
        )),
        Line::from(Span::styled("Press q to quit.", Style::new().fg(DIM))),
    ];
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .alignment(Alignment::Center)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(border(ORANGE)),
            ),
        area,
    );
}

fn rank_color(rank: usize) -> Color {
    match rank {
        1 => GOLD,
        2 => SILVER,
        3 => BRONZE,
        _ => CYAN,
    }
}

fn quality_color(score: f64) -> Color {
    if score >= 8.0 {
        GREEN
    } else if score >= 6.5 {
        GOLD
    } else if score >= 5.0 {
        ORANGE
    } else {
        RED
    }
}

fn format_elapsed(seconds: u64) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn pad_to(text: String, width: usize) -> String {
    let len = text.chars().count();
    if len >= width {
        text
    } else {
        format!("{}{}", text, " ".repeat(width - len))
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else if max_chars <= 1 {
        "…".repeat(max_chars)
    } else {
        let mut out: String = text.chars().take(max_chars - 1).collect();
        out.push('…');
        out
    }
}

fn open_in_browser(url: &str) {
    #[cfg(target_os = "macos")]
    let command = ("open", vec![url]);
    #[cfg(target_os = "windows")]
    let command = ("cmd", vec!["/C", "start", "", url]);
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let command = ("xdg-open", vec![url]);
    let _ = std::process::Command::new(command.0)
        .args(command.1)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ranking::{FinalResult, RankedOption};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn test_locations() -> Vec<Location> {
        vec![
            Location {
                label: "Home".to_string(),
                address: "123 Main St, Springfield, IL 62701".to_string(),
                lat: 39.7817,
                lng: -89.6501,
            },
            Location {
                label: "Work".to_string(),
                address: "456 Market Ave, Springfield, IL 62701".to_string(),
                lat: 39.7990,
                lng: -89.6440,
            },
        ]
    }

    fn test_config() -> Config {
        Config {
            model: "deepseek/deepseek-v4.1-flash-1214".to_string(),
            headless: true,
            tax_pct: 8.25,
            service_fee_pct: 15.0,
            default_delivery_fee: 3.99,
            scraper_dir: std::path::PathBuf::from("scraper"),
            python: None,
            max_turns: 40,
            openrouter_base_url: None,
            locations: test_locations(),
        }
    }

    fn sample_option() -> RankedOption {
        RankedOption {
            rank: 1,
            restaurant: "Test Kitchen".to_string(),
            restaurant_url: "https://www.ubereats.com/store/test-kitchen".to_string(),
            dish: "Margherita Pizza".to_string(),
            description: Some("Chewy crust and fresh basil.".to_string()),
            item_id: Some("test-item-id".to_string()),
            quality_score: 8.7,
            value_index: 100.0,
            yelp_rating: Some(4.6),
            yelp_review_count: Some(812),
            platform_rating: Some(4.7),
            reddit_quality: Some(8.5),
            review_summary: "Diners rave about the crust and say it travels well.".to_string(),
            why: "High quality at a moderate delivered total.".to_string(),
            deal_notes: vec![
                "Uber Eats $14.99 vs $12.00 at the restaurant (+24.9% markup)".to_string(),
                "Promo: 20% off $25+".to_string(),
            ],
            advertised_price: 14.99,
            actual_price: Some(12.0),
            actual_price_source: Some("https://test-kitchen.example.com/menu".to_string()),
            price_markup_pct: Some(24.9),
            delivery_fee: 1.99,
            tax: 1.24,
            service_fee: 2.25,
            tip: 1.0,
            total: 21.47,
            quality_per_dollar: 0.405,
        }
    }

    fn render(state: &AppState, width: u16, height: u16) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).expect("test terminal");
        let config = test_config();
        terminal
            .draw(|frame| draw(frame, state, &config))
            .expect("draw succeeds");
        format!("{:?}", terminal.backend())
    }

    #[test]
    fn menu_screen_renders_colorful_picker() {
        let state = AppState {
            screen: Some(Screen::Menu { selected: 0 }),
        };
        let output = render(&state, 110, 32);
        assert!(output.contains("PICK A CRAVING"));
        assert!(output.contains("Pizza"));
        assert!(output.contains("Vietnamese"));
        assert!(output.contains("Desserts"));
        assert!(output.contains("HOW HUNGRY WORKS"));
        assert!(output.contains("always $1.00"));
        assert!(output.contains("Addresses: Home"));
    }

    #[test]
    fn menu_screen_fits_all_categories_at_24_rows() {
        let state = AppState {
            screen: Some(Screen::Menu { selected: 12 }),
        };
        let output = render(&state, 100, 24);
        assert!(output.contains("Vietnamese"));
        assert!(output.contains("Desserts"));
    }

    #[test]
    fn location_screen_lists_home_and_work() {
        let state = AppState {
            screen: Some(Screen::Location {
                category: "Pizza".to_string(),
                selected: 0,
            }),
        };
        let output = render(&state, 110, 30);
        assert!(output.contains("123 Main St, Springfield, IL 62701"));
        assert!(output.contains("456 Market Ave, Springfield, IL 62701"));
        assert!(output.contains("SELECTED"));
        assert!(output.contains("start the hunt"));
    }

    #[test]
    fn hunting_screen_shows_live_feed_and_stats() {
        let (_tx, rx) = std::sync::mpsc::channel();
        let state = AppState {
            screen: Some(Screen::Hunting(HuntingState {
                category: "Pizza".to_string(),
                location: test_locations()[0].clone(),
                rx,
                handle: None,
                activities: vec![ActivityEntry {
                    kind: ActivityKind::Search,
                    message: "Searching Uber Eats for Pizza".to_string(),
                    elapsed: "00:02".to_string(),
                }],
                stats: Stats {
                    restaurants: 12,
                    items: 36,
                    reviews: 3,
                    price_checks: 2,
                },
                started: Instant::now(),
            })),
        };
        let output = render(&state, 110, 30);
        assert!(output.contains("HUNTING PIZZA"));
        assert!(output.contains("LIVE AGENT FEED"));
        assert!(output.contains("Searching Uber Eats for Pizza"));
        assert!(output.contains("RESTAURANTS"));
        assert!(output.contains("36"));
    }

    #[test]
    fn results_screen_shows_top_ten_details() {
        let result = FinalResult {
            category: "Pizza".to_string(),
            location_label: "Home".to_string(),
            location_address: test_locations()[0].address.clone(),
            options: vec![sample_option()],
            summary: "Agent-ranked. 1 option ranked by quality-to-value.".to_string(),
            warnings: Vec::new(),
        };
        let state = AppState {
            screen: Some(Screen::Results {
                result,
                selected: 0,
                detail_scroll: 0,
            }),
        };
        let output = render(&state, 120, 36);
        assert!(output.contains("Test Kitchen"));
        assert!(output.contains("Margherita Pizza"));
        assert!(output.contains("PRICE CHECK"));
        assert!(output.contains("DELIVERED TOTAL"));
        assert!(output.contains("$1.00"));
        assert!(output.contains("WHAT DINERS SAY"));
    }

    #[test]
    fn error_screen_explains_next_steps() {
        let state = AppState {
            screen: Some(Screen::Error(ErrorState {
                message: "OpenRouter is not configured.".to_string(),
                category: "Pizza".to_string(),
                location: Some(test_locations()[0].clone()),
            })),
        };
        let output = render(&state, 100, 30);
        assert!(output.contains("HUNT INTERRUPTED"));
        assert!(output.contains("OpenRouter is not configured."));
        assert!(output.contains("OPENROUTER_API_KEY"));
    }

    #[test]
    fn too_small_terminal_message_renders() {
        let state = AppState {
            screen: Some(Screen::Menu { selected: 0 }),
        };
        let output = render(&state, 60, 15);
        assert!(output.contains("Terminal is 60"));
    }

    #[test]
    fn confirm_order_screen_defaults_to_cancel_and_shows_totals() {
        let result = FinalResult {
            category: "Pizza".to_string(),
            location_label: "Home".to_string(),
            location_address: test_locations()[0].address.clone(),
            options: vec![sample_option()],
            summary: "Agent-ranked.".to_string(),
            warnings: Vec::new(),
        };
        let state = AppState {
            screen: Some(Screen::ConfirmOrder(ConfirmOrderState {
                result,
                selected: 0,
                choice: OrderChoice::Cancel,
                verification: None,
            })),
        };
        let output = render(&state, 120, 36);
        assert!(output.contains("CONFIRM ORDER"));
        assert!(output.contains("Margherita Pizza"));
        assert!(output.contains("No, go back"));
        assert!(output.contains("Yes, continue to Uber Eats checkout"));
        assert!(output.contains("DELIVERED TOTAL"));
        assert!(output.contains("WHAT HAPPENS WHEN YOU CONFIRM"));
        assert!(output.contains("private headless browser"));
        assert!(output.contains("presses Place order"));
    }

    #[test]
    fn order_status_screen_shows_sign_in_required_and_link() {
        let result = FinalResult {
            category: "Pizza".to_string(),
            location_label: "Home".to_string(),
            location_address: test_locations()[0].address.clone(),
            options: vec![sample_option()],
            summary: "Agent-ranked.".to_string(),
            warnings: Vec::new(),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let scraper = ScraperClient::new(std::path::PathBuf::from("scraper"), false, None);
        let state = AppState {
            screen: Some(Screen::OrderStatus(Box::new(OrderStatusState {
                result,
                selected: 0,
                stage: "Sign in to Uber Eats".to_string(),
                outcome: Some(OrderOutcome {
                    status: "sign_in_required".to_string(),
                    message: "Sign in to Uber Eats in the opened browser window.".to_string(),
                    url: Some("https://auth.uber.com/v2/?next_url=checkout".to_string()),
                    item_added: true,
                    sign_in_required: true,
                    order_placed: false,
                    checkout_total: None,
                    restaurant: Some("Test Kitchen".to_string()),
                    dish: Some("Margherita Pizza".to_string()),
                }),
                error: None,
                pending: false,
                signing_in: false,
                rx,
                tx,
                scraper,
                started: Instant::now(),
            }))),
        };
        let output = render(&state, 120, 34);
        assert!(output.contains("ORDER HANDOFF"));
        assert!(output.contains("SIGN-IN REQUIRED"));
        assert!(output.contains("auth.uber.com"));
        assert!(output.contains("Headless agent checkout"));
        assert!(output.contains("sign in once"));
    }

    #[test]
    fn confirm_order_shows_live_price_verification() {
        let result = FinalResult {
            category: "Pizza".to_string(),
            location_label: "Home".to_string(),
            location_address: test_locations()[0].address.clone(),
            options: vec![sample_option()],
            summary: "Agent-ranked.".to_string(),
            warnings: Vec::new(),
        };
        let check = LivePriceCheck {
            restaurant: "Test Kitchen".to_string(),
            dish: "Margherita Pizza".to_string(),
            item_id: Some("test-item-id".to_string()),
            menu_item_name: Some("Margherita Pizza".to_string()),
            found: true,
            advertised_price: Some(16.5),
            cached_price: Some(14.99),
            actual_price: Some(12.0),
            actual_price_source: Some("https://test-kitchen.example.com/menu".to_string()),
            actual_price_checked: true,
            price_changed: true,
            checked_at: Some("2026-12-15 18:00:00".to_string()),
            note: None,
        };
        let state = AppState {
            screen: Some(Screen::ConfirmOrder(ConfirmOrderState {
                result,
                selected: 0,
                choice: OrderChoice::Cancel,
                verification: Some(Ok(check)),
            })),
        };
        let output = render(&state, 120, 40);
        assert!(output.contains("LIVE CHECK"));
        assert!(output.contains("now $16.50"));
        assert!(output.contains("was $14.99"));
        assert!(output.contains("rechecked live"));
        assert!(output.contains("$12.00"));
    }

    #[test]
    fn verifying_screen_renders_cache_bypass_message() {
        let result = FinalResult {
            category: "Pizza".to_string(),
            location_label: "Home".to_string(),
            location_address: test_locations()[0].address.clone(),
            options: vec![sample_option()],
            summary: "Agent-ranked.".to_string(),
            warnings: Vec::new(),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        drop(tx);
        let scraper = ScraperClient::new(std::path::PathBuf::from("scraper"), true, None);
        let state = AppState {
            screen: Some(Screen::Verifying(VerifyingState {
                result,
                selected: 0,
                rx,
                scraper,
                started: Instant::now(),
            })),
        };
        let output = render(&state, 120, 32);
        assert!(output.contains("LIVE PRICE CHECK"));
        assert!(output.contains("Bypassing the 30-day cache"));
        assert!(output.contains("RECHECKING LIVE PRICES"));
        assert!(output.contains("20–45"));
    }
}
