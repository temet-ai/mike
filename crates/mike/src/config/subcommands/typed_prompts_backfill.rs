use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::dossier::build::classify_step::classify_operator_prompts_typed_in_loops;
use crate::dossier::build::{BuildConfig, build_sessions};
use crate::dossier::worker::DossierRuntime;
use crate::store::persistence::origin_backfill::repair::RepairOutcome;
use crate::store::persistence::origin_backfill::typed_prompts::{TypedPrompt, Window, by_session};
use crate::store::persistence::{PersistError, PersistHandle};

const SESSIONS_AT_ONCE: usize = 20;

#[derive(Debug, Clone, Copy)]
pub struct TypedPromptOptions {
    pub window: Window,
    pub batch: i64,
    pub execute: bool,
}

#[derive(Debug, Default, Serialize)]
pub struct TypedPromptSummary {
    pub stored_as_agents: u64,
    pub without_body: u64,
    pub to_relabel: u64,
    pub prompts_without_turn: u64,
    pub other_turns_to_open: u64,
    pub typed_in_loops: u64,
    pub repaired: RepairOutcome,
    pub sessions_awaiting_facts: u64,
    pub facts_written: u64,
}

struct Mislabelled {
    prompts: Vec<TypedPrompt>,
    summary: TypedPromptSummary,
}

fn opened_by(prompts: &[TypedPrompt], wanted: fn(&str) -> bool) -> u64 {
    prompts
        .iter()
        .filter(|prompt| prompt.opened_by.is_some_and(wanted))
        .count() as u64
}

async fn read_mislabelled(
    persist: &PersistHandle,
    opts: &TypedPromptOptions,
) -> Result<Mislabelled, PersistError> {
    let mut summary = TypedPromptSummary::default();
    let mut prompts = Vec::new();
    let mut after = (opts.window.0, 0_i64);
    loop {
        let page = persist
            .mislabelled_prompts_page(opts.window, after, opts.batch)
            .await?;
        let Some(last) = page.last else { break };
        after = last;
        summary.stored_as_agents += page.read;
        summary.without_body += page.without_body;
        prompts.extend(page.prompts);
    }
    summary.to_relabel = prompts.len() as u64;
    summary.prompts_without_turn = opened_by(&prompts, |opener| opener == "operator");
    summary.other_turns_to_open = opened_by(&prompts, |opener| opener != "operator");
    Ok(Mislabelled { prompts, summary })
}

async fn repair(
    persist: &PersistHandle,
    prompts: Vec<TypedPrompt>,
    outcome: &mut RepairOutcome,
) -> Result<(), PersistError> {
    for sessions in by_session(prompts).chunks(SESSIONS_AT_ONCE) {
        outcome.absorb(persist.repair_typed_prompts(&sessions.concat()).await?);
    }
    Ok(())
}

async fn build_facts(
    persist: &PersistHandle,
    session_ids: &[i64],
    now: DateTime<Utc>,
) -> Result<u64, PersistError> {
    let runtime = DossierRuntime::read(persist, DossierRuntime::default()).await;
    let cfg = BuildConfig {
        settle: runtime.settle,
        decisions: None,
        finish_checks_since: crate::finish_checks::closed_lately(now),
    };
    let mut written = 0;
    for sessions in session_ids.chunks(SESSIONS_AT_ONCE) {
        classify_operator_prompts_typed_in_loops(persist, sessions).await?;
        written += build_sessions(persist, sessions, now, &cfg)
            .await?
            .rows_written();
    }
    Ok(written)
}

pub async fn repair_typed_prompts(
    persist: &PersistHandle,
    opts: &TypedPromptOptions,
    mut emit: impl FnMut(&[TypedPrompt]) -> anyhow::Result<()>,
) -> anyhow::Result<TypedPromptSummary> {
    let Mislabelled {
        prompts,
        mut summary,
    } = read_mislabelled(persist, opts).await?;
    emit(&prompts)?;
    if opts.execute {
        repair(persist, prompts, &mut summary.repaired).await?;
    }
    let in_loops = persist.prompts_typed_in_loops(opts.window).await?;
    summary.typed_in_loops = in_loops.len() as u64;
    emit(&in_loops)?;
    if opts.execute {
        repair(persist, in_loops, &mut summary.repaired).await?;
    }
    let mut awaiting = persist.sessions_awaiting_turn_facts(opts.window).await?;
    awaiting.extend(&summary.repaired.sessions_changed);
    summary.sessions_awaiting_facts = awaiting.len() as u64;
    if opts.execute {
        let sessions = Vec::from_iter(awaiting);
        summary.facts_written = build_facts(persist, &sessions, Utc::now()).await?;
    }
    Ok(summary)
}
