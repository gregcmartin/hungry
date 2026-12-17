use crate::ranking::FinalResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityKind {
    Search,
    Menu,
    Reviews,
    Price,
    Rank,
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub struct Activity {
    pub kind: ActivityKind,
    pub message: String,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Stats {
    pub restaurants: usize,
    pub items: usize,
    pub reviews: usize,
    pub price_checks: usize,
}

#[derive(Debug, Clone)]
pub enum AgentEvent {
    Activity(Activity),
    Stats(Stats),
    Finished(Result<FinalResult, String>),
}
