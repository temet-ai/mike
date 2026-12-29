use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Value, json};

use super::limit;
use crate::llm::LlmError;
use crate::llm::link_state::{self, CLAUDE_ACCOUNT};
use crate::llm::outage::{self, NoticeKind};
use crate::machine_state::{Capability, nudge};
use crate::state_store::LinkRow;

#[cfg(test)]
#[path = "account_tests.rs"]
mod account_tests;

pub const RETRY_EVERY: TimeDelta = TimeDelta::minutes(30);
pub const CHECK_ACTOR: &str = "claude_account_check";
pub const SIGN_IN: &str = "claude auth login";
pub const BILLING_PAGE: &str = "https://claude.ai/settings/billing";
const REFUSED_STATUSES: [i64; 3] = [401, 402, 403];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub status: u16,
    pub said: String,
}

pub fn refusal_in(result: &Value) -> Option<Refusal> {
    if result.get("is_error").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let status = result
        .get("api_error_status")
        .and_then(Value::as_i64)
        .filter(|status| REFUSED_STATUSES.contains(status))?;
    Some(Refusal {
        status: u16::try_from(status).ok()?,
        said: result
            .get("result")
            .and_then(Value::as_str)
            .unwrap_or("no reason given")
            .to_owned(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub refusal: Refusal,
    pub since: DateTime<Utc>,
    failures: u32,
    announced: bool,
    retry_at: DateTime<Utc>,
    account: Option<String>,
}

impl Refused {
    fn started(refusal: Refusal, now: DateTime<Utc>) -> Self {
        Self {
            refusal,
            since: now,
            failures: 0,
            announced: false,
            retry_at: now + RETRY_EVERY,
            account: None,
        }
    }

    fn row(&self) -> LinkRow {
        LinkRow {
            failures: link_state::count(self.failures),
            failing_since: Some(self.since),
            announced: self.announced,
            hold_until: Some(self.retry_at),
            last_failure: Some(json!({
                "status": self.refusal.status,
                "message": self.refusal.said,
                "account": self.account,
            })),
            ..LinkRow::default()
        }
    }

    fn from_row(row: &LinkRow) -> Option<Self> {
        let last = row.last_failure.as_ref()?;
        let since = row.failing_since?;
        Some(Self {
            refusal: Refusal {
                status: u16::try_from(last.get("status")?.as_u64()?).ok()?,
                said: last.get("message")?.as_str()?.to_owned(),
            },
            since,
            failures: link_state::uncount(row.failures),
            announced: row.announced,
            retry_at: row.hold_until.unwrap_or(since + RETRY_EVERY),
            account: last
                .get("account")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
    }

    pub fn detail(&self) -> String {
        format!("HTTP {}: {}", self.refusal.status, self.refusal.said)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountNotice {
    kind: NoticeKind,
    message: String,
}

impl AccountNotice {
    fn refused(refused: &Refused) -> Self {
        Self {
            kind: NoticeKind::Down,
            message: format!(
                "Claude has refused the account this machine is signed in with since {}. Claude's answer: {} {}",
                since_text(refused.since),
                closed(&refused.detail()),
                fix_on("this machine")
            ),
        }
    }

    fn accepted(refused: &Refused) -> Self {
        Self {
            kind: NoticeKind::Recovered,
            message: format!(
                "Claude accepts this machine's account again. It had been refused since {}.",
                since_text(refused.since)
            ),
        }
    }
}

pub fn closed(sentence: &str) -> String {
    let sentence = sentence.trim_end();
    if sentence.ends_with(['.', '!', '?']) {
        sentence.to_owned()
    } else {
        format!("{sentence}.")
    }
}

pub fn since_text(since: DateTime<Utc>) -> String {
    since.format("%Y-%m-%d %H:%M UTC").to_string()
}

pub fn fix_on(place: &str) -> String {
    format!(
        "Run `{SIGN_IN}` on {place}, or pay or renew at {BILLING_PAGE}. mike tries again every {} minutes.",
        RETRY_EVERY.num_minutes()
    )
}

pub fn linked_fix_on(place: &str) -> String {
    fix_on(place).replace(
        BILLING_PAGE,
        &format!("[Claude's billing page]({BILLING_PAGE})"),
    )
}

pub fn tell(notice: Option<AccountNotice>) {
    let Some(notice) = notice else {
        return;
    };
    nudge(Capability::ClaudeAccount);
    let title = match notice.kind {
        NoticeKind::Down => "mike: Claude refuses this machine's account",
        NoticeKind::Recovered => "mike: Claude accepts this machine's account again",
    };
    outage::announce(notice.kind, title, notice.message);
}

#[derive(Debug)]
pub struct Retry(());

#[derive(Debug, Default)]
pub struct AccountHold {
    held: Mutex<Option<Refused>>,
    saved: bool,
}

pub static HOLD: AccountHold = AccountHold {
    held: Mutex::new(None),
    saved: true,
};

impl AccountHold {
    fn lock(&self) -> MutexGuard<'_, Option<Refused>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, held: Option<&Refused>) {
        if self.saved {
            link_state::save(CLAUDE_ACCOUNT, held.map(Refused::row).unwrap_or_default());
        }
    }

    pub(crate) fn restore(&self, row: &LinkRow) {
        *self.lock() = Refused::from_row(row);
    }

    pub fn current(&self) -> Option<Refused> {
        self.lock().clone()
    }

    pub fn admit(&self) -> Result<(), LlmError> {
        match self.lock().as_ref() {
            None => Ok(()),
            Some(refused) => Err(LlmError::AccountRefused {
                status: refused.refusal.status,
                ran: false,
                message: refused.refusal.said.clone(),
            }),
        }
    }

    pub fn refused(&self, refusal: Refusal, now: DateTime<Utc>) -> Option<AccountNotice> {
        let mut held = self.lock();
        let refused = held.get_or_insert_with(|| Refused::started(refusal.clone(), now));
        refused.refusal = refusal;
        refused.failures = refused.failures.saturating_add(1);
        let first = !std::mem::replace(&mut refused.announced, true);
        self.save(Some(refused));
        first.then(|| AccountNotice::refused(refused))
    }

    fn accepted(&self) -> Option<AccountNotice> {
        let mut held = self.lock();
        let ended = held.take()?;
        self.save(None);
        Some(AccountNotice::accepted(&ended))
    }

    pub fn settle(
        &self,
        outcome: &Result<Value, LlmError>,
        now: DateTime<Utc>,
    ) -> Option<AccountNotice> {
        let Err(LlmError::AccountRefused {
            status,
            ran: true,
            message,
        }) = outcome
        else {
            return None;
        };
        let refusal = Refusal {
            status: *status,
            said: message.clone(),
        };
        self.refused(refusal, now)
    }

    pub fn settle_retry(
        &self,
        _retry: Retry,
        outcome: &Result<Value, LlmError>,
        now: DateTime<Utc>,
    ) -> Option<AccountNotice> {
        match outcome {
            Ok(_) | Err(LlmError::UsageLimited { ran: true, .. }) => self.accepted(),
            Err(_) => self.settle(outcome, now),
        }
    }

    pub fn claim_retry(&self, now: DateTime<Utc>, account: Option<&str>) -> Option<Retry> {
        let mut held = self.lock();
        let refused = held.as_mut()?;
        let changed = match (refused.account.as_deref(), account) {
            (Some(known), Some(account)) => known != account,
            _ => false,
        };
        let due = changed || now >= refused.retry_at;
        let claimed = due && !limit::GATE.holding(Instant::now());
        if claimed {
            refused.retry_at = now + RETRY_EVERY;
        }
        if let Some(account) = account
            && (claimed || refused.account.is_none())
        {
            refused.account = Some(account.to_owned());
        }
        self.save(Some(refused));
        claimed.then_some(Retry(()))
    }
}
