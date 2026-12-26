use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use chrono::{DateTime, Duration, Utc};
use serde_json::json;

use crate::change_log::{ChangeSource, ChangeVia};
use std::sync::Arc;

use super::quiet_budget;
use crate::analysis::RerankService;
use crate::search_ranking::tuning::{Attempt, Grade, tune_without_loss};
use crate::search_ranking::{RANKING_KEYS, RankingConfig};
use crate::semantic::KnowledgeState;
use crate::semantic::knowledge_state::SettingWriter;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::search_grades::{NewTuningRun, StoredGrade, TuningOutcome};

pub const ACTOR: &str = "rerank_tuner";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tuned {
    AlreadyToday,
    TooFewGrades(usize),
    NoSettingsService,
    Recorded { kept: usize, tried: usize },
}

pub async fn tune_if_due(
    state: &KnowledgeState,
    persist: &PersistHandle,
    window_start: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<Tuned, crate::store::persistence::PersistError> {
    if persist.knowledge().search_tuned_since(window_start).await? {
        return Ok(Tuned::AlreadyToday);
    }
    let service = state.rerank_service();
    let config = service.current_config();
    let budget = quiet_budget(state);
    let stored = persist
        .knowledge()
        .search_grades_since(now - Duration::days(budget.lookback_days))
        .await?;
    let Split { used, relevant } = Split::of(stored);
    let graded = i32::try_from(used.len()).unwrap_or(i32::MAX);
    if used.len() < budget.min_graded_searches {
        tracing::debug!(
            with_use = used.len(),
            only_called_relevant = relevant.len(),
            needed = budget.min_graded_searches,
            "rerank_nightly: too few searches with a result a session used"
        );
        persist
            .knowledge()
            .insert_search_tuning_runs(TuningOutcome::TooFewGrades, &[], graded, now)
            .await?;
        return Ok(Tuned::TooFewGrades(used.len()));
    }
    let Some(settings) = state.settings() else {
        return Ok(Tuned::NoSettingsService);
    };
    let baseline = stored_baseline(state, &service);
    let attempts = tune_without_loss(
        &used,
        &relevant,
        &baseline,
        config.candidates,
        budget.min_gain,
    );
    let mut runs = Vec::with_capacity(attempts.len());
    for attempt in attempts {
        let run = apply(state, settings, &attempt, used.len()).await;
        runs.push(run);
    }
    let kept = runs.iter().filter(|run| run.kept).count();
    let tried = runs.len();
    let outcome = if kept > 0 {
        TuningOutcome::Changed
    } else {
        TuningOutcome::NoChange
    };
    persist
        .knowledge()
        .insert_search_tuning_runs(outcome, &runs, graded, now)
        .await?;
    Ok(Tuned::Recorded { kept, tried })
}

fn stored_baseline(state: &KnowledgeState, service: &RerankService) -> RankingConfig {
    let rows: Vec<(String, serde_json::Value)> = state
        .in_force
        .load()
        .row_list()
        .into_iter()
        .filter(|(key, _)| RANKING_KEYS.contains(&key.as_str()))
        .collect();
    let mut baseline = RankingConfig::default();
    for (key, value) in &rows {
        baseline.apply(key, value);
    }
    let running = service.ranking();
    let differing: Vec<&str> = RANKING_KEYS
        .into_iter()
        .filter(|key| running.value(key) != baseline.value(key))
        .collect();
    if !differing.is_empty() {
        tracing::warn!(
            keys = ?differing,
            "rerank_nightly: the running ranking differed from the stored settings; tuning from the stored values"
        );
        for (key, value) in &rows {
            service.apply_stored_setting(key, value);
        }
    }
    baseline
}

#[derive(Debug, Default, PartialEq)]
pub struct Split {
    pub used: Vec<Grade>,
    pub relevant: Vec<Grade>,
}

impl Split {
    pub fn of(stored: Vec<StoredGrade>) -> Self {
        let mut split = Self::default();
        for grade in stored {
            let of = |references: Vec<String>| {
                Grade::from_stored(grade.candidates.clone(), references)
                    .filter(|grade| !grade.used.is_empty())
            };
            split.used.extend(of(grade.used_references));
            split.relevant.extend(of(grade.relevant_references));
        }
        split
    }
}

async fn apply(
    state: &KnowledgeState,
    settings: &Arc<dyn SettingWriter>,
    attempt: &Attempt,
    graded_events: usize,
) -> NewTuningRun {
    let mut run = NewTuningRun {
        setting_key: attempt.key.to_owned(),
        before: attempt.before.clone(),
        after: attempt.after.clone(),
        score_before: attempt.score_before,
        score_after: attempt.score_after,
        kept: attempt.kept,
        reason: attempt.reason.clone(),
    };
    if !attempt.kept {
        return run;
    }
    let source = ChangeSource {
        via: ChangeVia::Mike,
        actor: Some(ACTOR.to_owned()),
        request_id: None,
        detail: json!({
            "before": attempt.before,
            "after": attempt.after,
            "score_before": attempt.score_before,
            "score_after": attempt.score_after,
            "graded_events": graded_events,
        }),
    };
    match settings
        .write(attempt.key, attempt.after.clone(), &source)
        .await
    {
        Ok(validated) => {
            state
                .rerank_service()
                .apply_setting(attempt.key, &validated);
        }
        Err(error) => {
            tracing::warn!(key = attempt.key, %error, "rerank_nightly: a tuned value was not accepted");
            run.kept = false;
            run.reason = format!("{}; the setting write failed: {error}", attempt.reason);
        }
    }
    run
}
