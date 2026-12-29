use chrono::{DateTime, Utc};

use super::fire::send_mail;
use super::words_prompt::{SYSTEM_PROMPT, WordsAnswer, WordsVerdict, ask_body, digest, schema};
use crate::base_state::BaseState;
use crate::llm::LlmError;
use crate::llm::side_call::{SideCallChain, SideCallOutcome};
use crate::roster_worker::build_client;
use crate::settings::local_llm::without_marked_off;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::conditions::holds::sql_check_due;
use crate::store::persistence::conditions::{ConditionRow, WordsSpec};
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;

const TURNS_READ: i64 = 3;
const TURN_CHARS: i32 = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Judged {
    Holds(bool),
    AnswerDue,
}

pub async fn judge(
    state: &BaseState,
    persist: &PersistHandle,
    row: &ConditionRow,
    spec: &WordsSpec,
    now: DateTime<Utc>,
) -> Result<Judged, String> {
    if !state.in_force.toggles().side_calls {
        return Ok(Judged::Holds(false));
    }
    let since = spec.since.unwrap_or(row.not_before);
    let gate = persist
        .fleet()
        .words_gate(row.id, spec.session_uuid, since)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("watched session {} is not known to mike", spec.session_uuid))?;
    if gate.answer_due {
        return Ok(Judged::AnswerDue);
    }
    let Some(through) = gate.through.filter(|_| gate.turn_landed) else {
        return Ok(Judged::Holds(false));
    };
    if !gate.ended_since_check && !sql_check_due(row, now) {
        return Ok(Judged::Holds(false));
    }
    persist
        .fleet()
        .stamp_condition_checked(row.id)
        .await
        .map_err(|e| e.to_string())?;
    let turns = persist
        .launch()
        .roster_recent_turns(gate.session_id, TURNS_READ, TURN_CHARS)
        .await
        .map_err(|e| e.to_string())?;
    let Some(answer) = ask_the_chain(state, persist, row, &digest(&spec.text, &turns)).await else {
        return Ok(Judged::Holds(false));
    };
    persist
        .fleet()
        .mark_condition_judged(row.id, through, (answer.answer.code(), &answer.reason))
        .await
        .map_err(|e| e.to_string())?;
    if answer.answer == WordsVerdict::Unsure {
        ask_once(state, persist, row, spec).await;
    }
    Ok(Judged::Holds(answer.answer == WordsVerdict::Holds))
}

async fn ask_the_chain(
    state: &BaseState,
    persist: &PersistHandle,
    row: &ConditionRow,
    user: &str,
) -> Option<WordsAnswer> {
    let settings = state.in_force.settings();
    let models = without_marked_off(&settings.side_call_models, &settings.side_call_models_off);
    let capabilities = persist.capabilities().await;
    let chain =
        SideCallChain::from_models(&models, &capabilities, |model| build_client(state, model));
    match chain
        .verdict::<WordsAnswer>(SYSTEM_PROMPT, user, schema())
        .await
    {
        Ok(outcome) => Some(log_judged(row, outcome)),
        Err(error) => {
            log_unjudged(row, &error);
            None
        }
    }
}

fn log_judged(row: &ConditionRow, outcome: SideCallOutcome<WordsAnswer>) -> WordsAnswer {
    tracing::info!(
        condition = %row.condition_uuid,
        model = outcome.model,
        answer = ?outcome.value.answer,
        reason = outcome.value.reason,
        "conditions: words judged"
    );
    outcome.value
}

fn log_unjudged(row: &ConditionRow, error: &LlmError) {
    tracing::warn!(condition = %row.condition_uuid, %error, "conditions: no model judged the words; trying again later");
}

async fn ask_once(
    state: &BaseState,
    persist: &PersistHandle,
    row: &ConditionRow,
    spec: &WordsSpec,
) {
    match persist.fleet().mark_condition_asked(row.id).await {
        Ok(true) => mail_the_watched_session(state, persist, row, spec).await,
        Ok(false) => {}
        Err(error) => log_ask_unrecorded(row, &error),
    }
}

async fn mail_the_watched_session(
    state: &BaseState,
    persist: &PersistHandle,
    row: &ConditionRow,
    spec: &WordsSpec,
) {
    if let Err(error) = send_mail(state, persist, spec.session_uuid, &ask_body(&spec.text)).await {
        tracing::warn!(condition = %row.condition_uuid, error, "conditions: asking the watched session failed");
    }
}

fn log_ask_unrecorded(row: &ConditionRow, error: &impl std::fmt::Display) {
    tracing::warn!(condition = %row.condition_uuid, %error, "conditions: recording the ask failed");
}
