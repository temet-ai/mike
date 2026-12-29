use thiserror::Error;

pub const SHARED_REFUSAL: &str = "shared_refusal: ";
pub const SESSION_REFUSAL: &str = "session_refusal: ";

#[derive(Debug, Error)]
pub enum LlmError {
    #[error("LLM request timed out")]
    Timeout,

    #[error("LLM HTTP error: status {status}")]
    Http { status: u16 },

    #[error("LLM response schema error: {0}")]
    Schema(#[from] serde_json::Error),

    #[error("LLM transport error: {0}")]
    Transport(String),

    #[error("OpenRouter call ceiling exceeded ({limit} calls per {window_secs}s)")]
    CeilingExceeded { limit: u32, window_secs: u64 },

    #[error(
        "side-call fallback allowance used up ({limit} calls an hour shared by every machine); the next call is allowed in {wait_secs}s"
    )]
    FallbackAllowanceUsed { limit: u32, wait_secs: u64 },

    #[error("OpenRouter call rate limit exceeded ({limit}/min)")]
    RateLimited { limit: u32 },

    #[error(
        "LLM response truncated by max_tokens={max_output_tokens} (finish_reason: length) — raise llm.max_output_tokens"
    )]
    OutputTruncated { max_output_tokens: u32 },

    #[error(
        "OpenRouter daily spend ceiling reached for this role: spent ${spent_usd:.4} against a guaranteed share of ${share_usd:.4}, and the shared remainder of the ${ceiling_usd:.2} daily ceiling is used up"
    )]
    SpendCeilingExceeded {
        spent_usd: f64,
        share_usd: f64,
        ceiling_usd: f64,
    },

    #[error("Claude usage limit reached; no claude call for the next {wait_secs}s: {message}")]
    UsageLimited {
        ran: bool,
        wait_secs: u64,
        message: String,
    },

    #[error("Claude refuses the account this machine is signed in with (HTTP {status}): {message}")]
    AccountRefused {
        status: u16,
        ran: bool,
        message: String,
    },

    #[error(
        "{used_pct}% of the Claude plan is used, and mike's background calls stop at {limit_pct}% (decisions.claude_plan_share_pct)"
    )]
    PlanLeftToSessions { used_pct: i64, limit_pct: i64 },

    #[error("model `{model}` runs on {provider}, which is unavailable: {missing}")]
    ProviderUnavailable {
        model: String,
        provider: &'static str,
        missing: String,
    },

    #[error(
        "OpenRouter key {scope} is out of credit (HTTP 402 within the last 15 minutes); no paid OpenRouter call until a top-up or a later success clears it"
    )]
    OutOfCredit { scope: String },

    #[error(
        "session {session_id} has had {calls} model calls in 24 h, at or over the limit of {cap} (session_actors.daily_call_cap)"
    )]
    SessionCapReached {
        session_id: i64,
        calls: i64,
        cap: i64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Session(i64, i32),
    Provider(i32),
    Role(i32),
}

impl Refusal {
    pub fn wait_secs(self) -> i32 {
        match self {
            Self::Session(_, secs) | Self::Provider(secs) | Self::Role(secs) => secs,
        }
    }
}

impl LlmError {
    pub fn refusal(&self) -> Option<Refusal> {
        let seconds = |n: u64| i32::try_from(n).unwrap_or(i32::MAX).max(1);
        Some(match self {
            Self::SessionCapReached { session_id, .. } => Refusal::Session(*session_id, 300),
            Self::UsageLimited { wait_secs, .. } => Refusal::Provider(seconds(*wait_secs)),
            Self::CeilingExceeded { window_secs, .. } => Refusal::Provider(seconds(*window_secs)),
            Self::RateLimited { .. } => Refusal::Provider(60),
            Self::ProviderUnavailable { .. } => Refusal::Provider(60),
            Self::AccountRefused { .. } => Refusal::Provider(60),
            Self::OutOfCredit { .. } => Refusal::Provider(900),
            Self::SpendCeilingExceeded { .. } => Refusal::Role(300),
            Self::FallbackAllowanceUsed { wait_secs, .. } => Refusal::Role(seconds(*wait_secs)),
            Self::PlanLeftToSessions { .. } => Refusal::Role(600),
            _ => return None,
        })
    }

    pub fn limit_name(&self) -> &'static str {
        match self {
            Self::SessionCapReached { .. } => "session_cap",
            Self::UsageLimited { .. } => "usage_limit",
            Self::AccountRefused { .. } => "account_refused",
            Self::PlanLeftToSessions { .. } => "plan_left_to_sessions",
            Self::CeilingExceeded { .. } => "call_ceiling",
            Self::RateLimited { .. } => "rate_limit",
            Self::OutOfCredit { .. } => "out_of_credit",
            Self::SpendCeilingExceeded { .. } => "spend_ceiling",
            Self::FallbackAllowanceUsed { .. } => "fallback_allowance",
            _ => "unavailable",
        }
    }

    pub fn is_refusal(&self) -> bool {
        self.refusal().is_some()
    }

    pub fn retry_reason(&self) -> String {
        match self.refusal() {
            Some(Refusal::Session(..)) => format!("{SESSION_REFUSAL}{self}"),
            Some(Refusal::Provider(_) | Refusal::Role(_)) => format!("{SHARED_REFUSAL}{self}"),
            None => self.to_string(),
        }
    }

    pub fn is_credential_failure(&self) -> bool {
        matches!(self, LlmError::Http { status: 401..=403 })
    }
}
