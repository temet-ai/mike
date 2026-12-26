use crate::store::persistence::dossier_repo::DossierPersist as _;
pub mod assemble;
pub mod checks;
pub mod classify_step;
pub mod ended_on;
pub mod load_step;
pub mod resolve;
pub mod session_class;
pub mod session_step;

#[cfg(test)]
pub mod checks_tests;
#[cfg(test)]
pub mod ended_on_tests;
#[cfg(test)]
pub mod resolve_tests;
#[cfg(test)]
pub mod session_class_tests;
#[cfg(test)]
mod typed_in_loop_db_tests;

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};

use crate::dossier::asking::Asking;
use crate::dossier::probe_point::Verdicts;
use crate::session_state::kind::{KindRule, SessionKind};
use crate::store::persistence::turn_facts::{OpenedByRow, TurnFactsRow};
use crate::store::persistence::{PersistError, PersistHandle};
use crate::wire::genuine::CLASSIFIER_VERSION;

pub const BUILDER_VERSION: &str = "turn-facts-v1";
pub const LINKS_LOOK_BACK: chrono::Duration = chrono::Duration::days(45);
pub const MOST_LINKED: i64 = 2_000;

const UPSERT_CHUNK: usize = 500;

#[derive(Clone)]
pub struct BuildConfig {
    pub settle: Duration,
    pub decisions: Option<crate::llm::decisions::env::DecisionEnv>,
    pub finish_checks_since: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BuildReport {
    pub classified: u64,
    pub opened_by_filled: u64,
    pub inserted: u64,
    pub updated: u64,
    pub reclassified: u64,
    pub skipped_stale: u64,
    pub stamped: u64,
    pub entries: crate::dossier::entries::EntriesReport,
    pub steering_facts: u64,
    pub finish_checks: u64,
    pub asking: Asking,
}

impl BuildReport {
    pub fn rows_written(&self) -> u64 {
        self.inserted + self.updated
    }

    pub fn absorb(&mut self, other: &BuildReport) {
        self.classified += other.classified;
        self.opened_by_filled += other.opened_by_filled;
        self.inserted += other.inserted;
        self.updated += other.updated;
        self.reclassified += other.reclassified;
        self.skipped_stale += other.skipped_stale;
        self.stamped += other.stamped;
        self.entries.absorb(&other.entries);
        self.steering_facts += other.steering_facts;
        self.finish_checks += other.finish_checks;
        self.asking = self.asking.and(other.asking);
    }
}

#[derive(Debug, Clone, Default)]
pub struct BuildPlan {
    pub rows: Vec<TurnFactsRow>,
    pub unchanged_turn_ids: Vec<i64>,
    pub opened_by: Vec<OpenedByRow>,
    pub would_insert: u64,
    pub would_update: u64,
    pub skipped_stale: u64,
    pub kinds: Vec<(i64, SessionKind, KindRule)>,
    pub asking: Asking,
}

pub async fn plan_sessions(
    persist: &PersistHandle,
    session_ids: &[i64],
    now: DateTime<Utc>,
    cfg: &BuildConfig,
) -> Result<BuildPlan, PersistError> {
    let mut plan = BuildPlan::default();
    if session_ids.is_empty() {
        return Ok(plan);
    }
    let mut loaded = load_step::load_batch(persist, session_ids, now).await?;
    loaded.probe_verdicts = Verdicts::in_force(cfg.decisions.as_ref());
    let in_question = session_step::probe_questions(&loaded, session_ids, now);
    loaded.work = load_step::load_work(persist, &in_question, now).await?;
    if let Some(env) = &cfg.decisions {
        plan.asking = crate::dossier::probe_point::fill(
            env,
            session_step::probe_candidates(&loaded, session_ids, now),
        )
        .await;
    }
    plan.opened_by =
        classify_step::derive_opened_by(&loaded.streams, &HashMap::new(), &mut loaded.turns);
    let mut fresh = load_step::load_fresh(persist, &loaded, session_ids).await?;
    let stale = load_step::settled_stale_final_texts(&loaded, &fresh, now - cfg.settle);
    if persist
        .dossier()
        .refresh_final_assistant_text(&stale)
        .await?
        > 0
    {
        fresh = load_step::load_fresh(persist, &loaded, session_ids).await?;
    }
    for session_id in session_ids {
        let built = session_step::build_session_rows(&loaded, &fresh, *session_id, now, cfg);
        plan.skipped_stale += built.skipped_stale;
        if let Some(found) = built.found_kind {
            plan.kinds.push((*session_id, found.kind, found.rule));
        }
        for row in built.rows {
            match loaded.existing.get(&row.operator_turn_id) {
                None => plan.would_insert += 1,
                Some(old) if assemble::materially_differs(old, &row) => plan.would_update += 1,
                Some(_) => {
                    plan.unchanged_turn_ids.push(row.operator_turn_id);
                    continue;
                }
            }
            plan.rows.push(row);
        }
    }
    Ok(plan)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClassifyOutcome {
    pub classified: u64,
    pub opened_by: u64,
}

pub async fn classify_stage(
    persist: &PersistHandle,
    session_ids: &[i64],
    now: DateTime<Utc>,
    execute: bool,
) -> Result<ClassifyOutcome, PersistError> {
    let typed_in_loops = persist
        .dossier()
        .load_operator_prompts_typed_in_loops(session_ids, CLASSIFIER_VERSION)
        .await?;
    let mut reread = classify_step::start_classes(&typed_in_loops);
    let classified = if execute {
        classify_step::relabel(persist, &typed_in_loops).await?;
        classify_step::ensure_classifications(persist, session_ids).await?
    } else {
        let pending = persist
            .dossier()
            .load_prompts_needing_classification(session_ids, CLASSIFIER_VERSION)
            .await?;
        reread.extend(classify_step::start_classes(&pending));
        pending.len() as u64
    };
    let (streams, mut turns) = load_step::load_streams_and_turns(persist, session_ids, now).await?;
    let rows = classify_step::derive_opened_by(&streams, &reread, &mut turns);
    let opened_by = if execute {
        persist
            .dossier()
            .fill_operator_turn_opened_by(&rows)
            .await?
    } else {
        rows.len() as u64
    };
    Ok(ClassifyOutcome {
        classified,
        opened_by,
    })
}

pub async fn build_sessions(
    persist: &PersistHandle,
    session_ids: &[i64],
    now: DateTime<Utc>,
    cfg: &BuildConfig,
) -> Result<BuildReport, PersistError> {
    let mut report = BuildReport::default();
    if session_ids.is_empty() {
        return Ok(report);
    }
    report.classified =
        classify_step::classify_operator_prompts_typed_in_loops(persist, session_ids).await?;
    persist
        .dossier()
        .link_new_messages(Some(session_ids), (now - LINKS_LOOK_BACK, MOST_LINKED), now)
        .await?;
    let plan = plan_sessions(persist, session_ids, now, cfg).await?;
    report.opened_by_filled = persist
        .dossier()
        .fill_operator_turn_opened_by(&plan.opened_by)
        .await?;
    report.skipped_stale = plan.skipped_stale;
    PersistHandle::record_kinds(persist.pool(), &plan.kinds).await?;
    for chunk in plan.rows.chunks(UPSERT_CHUNK) {
        let outcome = persist.dossier().upsert_turn_facts(chunk).await?;
        report.inserted += outcome.inserted;
        report.updated += outcome.updated;
        report.reclassified += outcome.reclassified;
        let rebuilt: Vec<i64> = chunk.iter().map(|row| row.operator_turn_id).collect();
        crate::dossier::entries::realign_promises(persist, &rebuilt).await?;
    }
    report.finish_checks =
        crate::finish_checks::record(persist, session_ids, cfg.finish_checks_since, true).await?;
    report.stamped = persist
        .dossier()
        .stamp_turn_facts_built_at(&plan.unchanged_turn_ids, now)
        .await?;
    report.entries = crate::dossier::entries::run_after_build(
        persist,
        session_ids,
        cfg.settle,
        cfg.decisions.as_ref(),
    )
    .await?;
    report.asking = plan.asking.and(report.entries.asking);
    report.steering_facts = crate::dossier::steering_facts::for_closed_turns(persist, session_ids)
        .await?
        .written;
    Ok(report)
}
