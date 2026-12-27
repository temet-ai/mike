use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Comparison, Live, by_default, revision};
use crate::llm::decisions::learning::policy::Policy;
use crate::llm::decisions::learning::run_store::{Asked, LastRun};
use crate::llm::decisions::learning::study::{
    Decision, LEAST_COVERAGE_FOR_SPEED, MOST_MICROS, Study,
};
use crate::settings::SettingsOverlay;
use crate::store::persistence::{PersistError, PersistHandle};

impl Comparison {
    fn comparable(&self, policy: &Policy) -> bool {
        self.groups >= policy.test_groups()
            && self.fitted_groups <= self.fully_fitted + self.overlaid
            && self.calls > 0
            && self.calls == self.fully_fitted + self.overlaid + self.same_fallback + self.failures
            && self.missing + self.changed_batch + self.unconfirmed + self.missed_deadline == 0
            && self.before.is_some()
            && self.with_fit.is_some()
            && self.fit_only.is_some()
    }

    pub(super) fn representative(&self, policy: &Policy) -> bool {
        self.comparable(policy) && self.fitted_groups >= policy.test_groups()
    }

    fn within_budget(&self) -> bool {
        let (Some(before), Some(after)) = (&self.before, &self.with_fit) else {
            return false;
        };
        self.newly_late == 0
            && self
                .fit_only
                .as_ref()
                .is_some_and(|cost| cost.p95_us <= MOST_MICROS)
            && after.median_us <= before.median_us.saturating_add(MOST_MICROS)
            && after.p95_us <= before.p95_us.saturating_add(MOST_MICROS)
    }

    pub(super) fn faster(&self, policy: &Policy) -> bool {
        let (Some(before), Some(after)) = (&self.before, &self.with_fit) else {
            return false;
        };
        self.comparable(policy)
            && self.within_budget()
            && self.fully_fitted as f64 / self.calls as f64 >= LEAST_COVERAGE_FOR_SPEED
            && self.saving_low_us.is_some_and(|low| low > 0.0)
            && after.median_us < before.median_us
            && after.p95_us < before.p95_us
    }
}

fn scope(asked: &Asked, host: Option<Uuid>) -> Value {
    json!([asked.point, asked.variant, asked.axis, host])
}

fn measured(study: &Study, policy: &Policy) -> Option<Comparison> {
    let metrics = &study.metrics;
    let report: Comparison = serde_json::from_value(metrics["speed"].clone()).ok()?;
    let ids: BTreeSet<Uuid> = serde_json::from_value(metrics["speed_attempts"].clone()).ok()?;
    let matched = report.candidate == study.model.as_ref()?.digest()
        && !metrics["speed_revision"].as_str()?.trim().is_empty()
        && ids.len() == report.calls
        && metrics["speed_attempts"].as_array()?.len() == report.calls
        && (policy.cutoffs.is_some() || policy.whole_call)
        && metrics["compared"]["groups"].as_u64()? >= policy.test_groups() as u64
        && metrics["lost_answers"] == 0;
    matched.then_some(report)
}

pub(super) fn proven(study: &Study, policy: &Policy) -> bool {
    let Some(margin) = policy.speed_margin else {
        return false;
    };
    let metrics = &study.metrics;
    metrics["try_speed"] == true
        && (metrics["live_test"].is_null() || metrics["live_test"]["worst_case"]["unknown"] == 0)
        && policy.cutoffs.is_some()
        && metrics["whole_fit_coverage"]
            .as_f64()
            .is_some_and(|coverage| coverage >= LEAST_COVERAGE_FOR_SPEED)
        && metrics["compared"]["gain_low"]
            .as_f64()
            .is_some_and(|low| low >= -margin)
        && measured(study, policy).is_some_and(|report| report.faster(policy))
}

fn better(study: &Study, policy: &Policy) -> bool {
    let live = &study.metrics["live_test"];
    if !live.is_null() {
        let worst = &live["worst_case"];
        let sufficient = worst["gain_low"]
            .as_f64()
            .is_some_and(|gain| gain > policy.min_gain)
            && worst["veto"].is_null()
            && worst["chance_of_luck"]
                .as_f64()
                .zip(study.metrics["compared"]["certainty"].as_f64())
                .is_some_and(|(p, certainty)| p <= (1.0 - certainty) / 2.0);
        if !sufficient {
            return false;
        }
    }
    study.metrics["compared"]["gain_low"]
        .as_f64()
        .is_some_and(|gain| gain > policy.min_gain)
        && measured(study, policy)
            .is_some_and(|report| report.representative(policy) && report.within_budget())
}

pub(in crate::llm::decisions::learning) fn approved(
    asked: &Asked,
    host: Option<Uuid>,
    study: &Study,
    policy: &Policy,
) -> bool {
    let passes = match study.decision {
        Decision::Better => better(study, policy),
        Decision::Faster => proven(study, policy),
        Decision::Kept | Decision::Insufficient => return true,
    };
    passes && host.is_some() && study.metrics["speed_scope"] == scope(asked, host)
}

pub(super) async fn sample(
    persist: &PersistHandle,
    asked: &Asked,
    revision: Option<&str>,
    check_only: bool,
) -> Result<Vec<Live>, PersistError> {
    let Some(revision) = revision.filter(|name| !name.trim().is_empty()) else {
        return Ok(Vec::new());
    };
    let rule = by_default::revision(&asked.point, &asked.variant, &asked.axis);
    if rule.as_deref().is_some_and(|current| current != revision) {
        return Ok(Vec::new());
    }
    let rows = crate::metrics::time_db(
        "learning_speed",
        sqlx::query_as(include_str!("../sql/speed.sql"))
            .bind(&asked.point)
            .bind(&asked.variant)
            .bind(revision)
            .bind(persist.host_machine())
            .bind(&asked.axis)
            .bind(check_only)
            .bind(rule.is_some())
            .fetch_all(persist.pool()),
    )
    .await?;
    Ok(rows)
}

#[derive(Deserialize, Serialize)]
pub(super) struct Waiting {
    minimum: usize,
    attempts: BTreeMap<Uuid, bool>,
}

impl Waiting {
    pub(super) fn for_calls(rows: &[Live], policy: &Policy) -> Self {
        Self {
            minimum: policy.test_groups(),
            attempts: rows.iter().map(|row| (row.id, row.unconfirmed)).collect(),
        }
    }

    pub(super) fn fresh(&self, rows: &[Live]) -> bool {
        let confirmed = |row: &&Live| row.outcome == "answered" && !row.unconfirmed;
        let groups: BTreeSet<_> = rows
            .iter()
            .filter(confirmed)
            .map(|r| &r.group_key)
            .collect();
        groups.len() >= self.minimum
            && rows.iter().any(|row| match self.attempts.get(&row.id) {
                None => true,
                Some(unconfirmed) => *unconfirmed && !row.unconfirmed,
            })
    }
}

pub(in crate::llm::decisions::learning) async fn revisit(
    persist: &PersistHandle,
    asked: &Asked,
    overlay: &SettingsOverlay,
    last: &LastRun,
) -> Result<bool, PersistError> {
    let Some(waited) = &last.timing_wait else {
        return Ok(last.held_back);
    };
    let waited: Waiting = serde_json::from_value(waited.clone())?;
    let revision = revision(asked, overlay);
    let rows = sample(persist, asked, revision.as_deref(), true).await?;
    Ok(waited.fresh(&rows))
}

pub(super) fn decide(
    asked: &Asked,
    host: Option<Uuid>,
    study: &mut Study,
    policy: &Policy,
    report: &Comparison,
    rows: &[Live],
) {
    study.metrics["speed_scope"] = scope(asked, host);
    let was_better = study.decision == Decision::Better;
    let sufficient = if was_better {
        report.representative(policy)
    } else {
        report.comparable(policy)
    };
    if !sufficient || measured(study, policy).is_none() || host.is_none() {
        study.metrics["timing_wait"] = json!(Waiting::for_calls(rows, policy));
        study.reason = format!(
            "waiting for comparable timings from {} independent groups, saw {} fitted groups in {} calls ({} missing, {} changed batches, {} unconfirmed)",
            policy.test_groups(),
            report.fitted_groups,
            report.calls,
            report.missing,
            report.changed_batch,
            report.unconfirmed
        );
    } else if !report.within_budget() {
        study.metrics["timing_wait"] = json!(Waiting::for_calls(rows, policy));
        study.reason = "the measured fitted path missed its latency budget".into();
    } else if was_better && better(study, policy) {
        return;
    } else if !was_better && proven(study, policy) {
        study.decision = Decision::Faster;
        study.reason = format!(
            "lower median and p95 in a paired replay of {} live calls in {} groups, including fallback",
            report.calls, report.groups
        );
        return;
    } else {
        study.reason = "the paired timing and quality comparison did not pass".into();
    }
    study.decision = Decision::Kept;
}
