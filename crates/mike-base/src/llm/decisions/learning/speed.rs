mod gate;

pub(super) use gate::{approved, revisit};

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::compare::{GroupSum, doubt_after, interval};
use super::example::axis_of;
use super::features::{OWN_NUMBERS, stripped};
use super::policy::Policy;
use super::run_store::Asked;
use super::served::{Served, version};
use super::study::{Decision, Study};
use crate::llm::decisions::by_default;
use crate::llm::decisions::fitted::{Fitted, LEARNED};
use crate::llm::decisions::ours::Ours;
use crate::llm::decisions::record::CallResult;
use crate::llm::decisions::{Answer, DecisionRequest, DecisionResponse, Question, registry};
use crate::settings::SettingsOverlay;
use crate::store::persistence::{PersistError, PersistHandle};

pub(super) fn revision(asked: &Asked, overlay: &SettingsOverlay) -> Option<String> {
    if let Some(rule) = by_default::revision(&asked.point, &asked.variant, &asked.axis) {
        return Some(rule);
    }
    let point = registry::get(&asked.point)?.point;
    let model = Ours::at(point, overlay).revision();
    Some(match version(point, &asked.variant) {
        Some(other) => format!("{model}+{other}"),
        None => model,
    })
}

#[derive(sqlx::FromRow)]
struct Live {
    id: Uuid,
    group_key: String,
    outcome: String,
    took_ms: Option<i32>,
    deadline_ms: Option<i32>,
    effect_us: Option<i64>,
    prompt_ms: Option<i32>,
    state: Option<Value>,
    features: Option<Value>,
    questions: Option<Value>,
    answers: Option<Value>,
    timing: Option<Value>,
    unconfirmed: bool,
    joined: bool,
    direct: bool,
}

#[derive(Default, Debug, Serialize, Deserialize)]
struct Percentiles {
    median_us: u64,
    p95_us: u64,
}

fn percentiles(mut times: Vec<u64>) -> Option<Percentiles> {
    times.sort_unstable();
    let at = |percent: usize| times[(times.len() * percent).div_ceil(100) - 1];
    (!times.is_empty()).then(|| Percentiles {
        median_us: at(50),
        p95_us: at(95),
    })
}

#[derive(Default, Debug, Serialize, Deserialize)]
struct Comparison {
    candidate: String,
    calls: usize,
    groups: usize,
    fitted_groups: usize,
    fully_fitted: usize,
    overlaid: usize,
    same_fallback: usize,
    changed_batch: usize,
    failures: usize,
    timed_out: usize,
    unconfirmed: usize,
    missing: usize,
    newly_late: usize,
    missed_deadline: usize,
    before: Option<Percentiles>,
    with_fit: Option<Percentiles>,
    fit_only: Option<Percentiles>,
    saving_low_us: Option<f64>,
}

#[derive(Default)]
struct Measurements {
    report: Comparison,
    groups: BTreeMap<String, GroupSum>,
    fitted: BTreeSet<String>,
    before: Vec<u64>,
    after: Vec<u64>,
    cost: Vec<u64>,
    attempts: Vec<Uuid>,
}

enum Route {
    All,
    None,
    Overlay,
    Partial,
}

struct Trial {
    micros: u64,
    route: Route,
}

fn overlay(row: &Live, request: &DecisionRequest, fit: &Fitted, decides: bool) -> Option<Route> {
    let answers: BTreeMap<String, Answer> = serde_json::from_value(row.answers.clone()?).ok()?;
    if !answers.keys().eq(request.questions.keys()) {
        return None;
    }
    let response = DecisionResponse {
        model: request.model.clone(),
        answers,
        usage: Default::default(),
    };
    let elapsed = row.timing.as_ref()?["fallback_us"].as_u64()?;
    let (_, call, reply) = fit.after_fallback(
        (Value::Null, CallResult::default(), Ok(response)),
        request.questions.len(),
        Duration::from_micros(elapsed),
    );
    if call.answers.is_none() || reply.ok()?.answers.len() != request.questions.len() {
        return None;
    }
    std::hint::black_box(fit.rows());
    Some(if decides { Route::Overlay } else { Route::None })
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static FIXTURE_LOOKUP_MICROS: u64;
}

fn measure(row: &Live, candidate: &Arc<Served>) -> Option<Trial> {
    let mut state = row.state.clone()?;
    let features = row.features.as_ref()?.as_object()?;
    if !features.is_empty() {
        state
            .as_object_mut()?
            .insert(OWN_NUMBERS.into(), Value::Object(features.clone()));
    }
    let questions: BTreeMap<String, Question> =
        serde_json::from_value(row.questions.clone()?).ok()?;
    if questions.is_empty() || (row.direct && questions.len() != 1) {
        return None;
    }
    let started = Instant::now();
    let fit = Fitted::lookup(
        &candidate.point,
        &candidate.variant,
        &state,
        &questions,
        Some(candidate),
    );
    let request = DecisionRequest {
        model: LEARNED.into(),
        state: stripped(state),
        questions,
    };
    let decides = request
        .questions
        .keys()
        .any(|key| axis_of(key) == candidate.axis && fit.decides(key));
    let route = if fit.answers_all(&request.questions) {
        if !decides {
            return None;
        }
        if row.direct {
            std::hint::black_box(fit.answers());
            std::hint::black_box(fit.rows());
        } else {
            let (_, call, response) = fit.alone(&request);
            if call.answers.is_none() || response.ok()?.answers.len() != request.questions.len() {
                return None;
            }
        }
        Route::All
    } else if fit.is_empty() {
        Route::None
    } else {
        overlay(row, &request, &fit, decides).unwrap_or(Route::Partial)
    };
    let micros = u64::try_from(started.elapsed().as_nanos().div_ceil(1_000)).ok()?;
    #[cfg(test)]
    let micros = FIXTURE_LOOKUP_MICROS
        .try_with(|cost| *cost)
        .unwrap_or(micros);
    Some(Trial { route, micros })
}

fn micros(time: i32) -> Option<u64> {
    Some(u64::try_from(time).ok()? * 1_000)
}

impl Measurements {
    fn add(&mut self, row: &Live, trial: Option<Trial>) {
        self.report.calls += 1;
        self.attempts.push(row.id);
        self.report.timed_out += usize::from(row.outcome == "timeout");
        let failed = row.outcome != "answered";
        self.report.unconfirmed += usize::from(row.unconfirmed && !failed);
        self.report.failures += usize::from(failed);
        let Some(before) = row.took_ms.and_then(micros) else {
            self.report.missing += 1;
            return;
        };
        let delivery = row
            .effect_us
            .and_then(|value| u64::try_from(value).ok())
            .unwrap_or(0);
        let prompt = row.prompt_ms.and_then(micros).unwrap_or(0);
        let elapsed = row
            .timing
            .as_ref()
            .and_then(|t| t["elapsed_us"].as_u64())
            .unwrap_or_default();
        let before = before.max(elapsed);
        let observed = before.max(delivery).max(prompt);
        self.before.push(observed);
        if failed {
            let added = trial.map(|t| t.micros);
            if added.is_none() {
                self.report.missing += 1;
            }
            self.pair(row, observed, observed.saturating_add(added.unwrap_or(0)));
            return;
        }
        let limit = row.deadline_ms.and_then(micros);
        if limit.is_none() && !(row.direct && row.deadline_ms.is_none()) {
            self.report.missing += 1;
            return;
        }
        if limit.is_some_and(|end| before >= end) {
            self.report.missed_deadline += 1;
            self.pair(row, observed, observed);
            return;
        }
        let Some(trial) = trial else {
            self.report.missing += 1;
            return;
        };
        self.cost.push(trial.micros);
        let Some((fallback, lookup)) = comparable(row) else {
            self.report.missing += 1;
            return;
        };
        let saved = match trial.route {
            Route::All => {
                self.report.fully_fitted += 1;
                self.fitted.insert(row.group_key.clone());
                fallback.saturating_sub(u64::from(row.direct)).min(before)
            }
            Route::Overlay if fallback > 0 => {
                self.report.overlaid += 1;
                self.fitted.insert(row.group_key.clone());
                0
            }
            Route::None if fallback > 0 => {
                self.report.same_fallback += 1;
                0
            }
            Route::None | Route::Overlay | Route::Partial => {
                self.report.changed_batch += 1;
                return;
            }
        };
        let added = trial
            .micros
            .saturating_sub(lookup.saturating_sub(u64::from(row.direct)));
        let after = observed.saturating_sub(saved).saturating_add(added);
        let late_prompt = prompt > 0
            && prompt <= 600_000
            && prompt.saturating_sub(saved).saturating_add(added) > 600_000;
        if late_prompt
            || limit.is_some_and(|end| before.saturating_sub(saved).saturating_add(added) >= end)
        {
            self.report.newly_late += 1;
        }
        self.pair(row, observed, after);
    }

    fn pair(&mut self, row: &Live, before: u64, after: u64) {
        self.after.push(after);
        let group = self.groups.entry(row.group_key.clone()).or_default();
        group.cases += 1;
        group.sum += before as f64 - after as f64;
    }

    fn finish(mut self, digest: String, looks: usize) -> (Comparison, Vec<Uuid>) {
        self.report.candidate = digest;
        self.report.groups = self.groups.len();
        self.report.fitted_groups = self.fitted.len();
        self.report.before = percentiles(self.before);
        self.report.fit_only = percentiles(self.cost);
        if self.report.calls == self.after.len() && self.report.calls > 0 {
            self.report.with_fit = percentiles(self.after);
            let grouped = self.groups.into_values().collect::<Vec<_>>();
            let (low, _) = interval(&grouped, doubt_after(looks), 1067);
            self.report.saving_low_us = Some(low);
        }
        (self.report, self.attempts)
    }
}

fn comparable(row: &Live) -> Option<(u64, u64)> {
    let timing = row.timing.as_ref()?;
    let fallback = timing["fallback_us"].as_u64()?;
    let lookup = timing["lookup_us"].as_u64()?;
    let elapsed = timing["elapsed_us"].as_u64()?;
    let keys = row.questions.as_ref()?.as_object()?.len();
    if row.joined || keys == 0 || elapsed == 0 || lookup > elapsed {
        return None;
    }
    if timing["decided"] == keys && timing["remaining"] == 0 && fallback == 0 {
        return Some((0, lookup));
    }
    let decided = timing["decided"].as_u64()?;
    let original = decided == 0 || (timing["full_fallback"] == true && decided < keys as u64);
    (original
        && timing["remaining"] == keys
        && lookup.saturating_add(fallback) <= elapsed.saturating_add(1)
        && fallback > 0)
        .then_some((fallback, lookup))
}

pub(super) async fn verify(
    persist: &PersistHandle,
    asked: &Asked,
    revision: Option<&str>,
    policy: &Policy,
    study: &mut Study,
) -> Result<(), PersistError> {
    let speed = study.metrics["try_speed"] == true;
    if !speed && study.decision != Decision::Better {
        return Ok(());
    }
    let Some(model) = study.model.clone() else {
        study.decision = Decision::Kept;
        study.reason = "no candidate to time".into();
        return Ok(());
    };
    let candidate = Arc::new(Served {
        point: asked.point.clone(),
        variant: asked.variant.clone(),
        axis: asked.axis.clone(),
        artifact_id: 0,
        whole_call: policy.whole_call,
        cutoffs_now: policy.cutoffs.as_ref().map(|x| x.0.clone()),
        digest: model.digest(),
        model,
    });
    let rows = gate::sample(persist, asked, revision, false).await?;
    let mut measured = Measurements::default();
    for row in &rows {
        measured.add(row, measure(row, &candidate));
        tokio::task::yield_now().await;
    }
    let looks = study.metrics["earlier_looks_at_this_test"]
        .as_u64()
        .unwrap_or_default();
    let (report, attempts) = measured.finish(candidate.digest.clone(), looks as usize);
    study.metrics["speed"] = json!(report);
    study.metrics["speed_basis"] = json!(
        "Saved live calls with the fitted path timed on the same host. Mixed answers keep the full model request and add the measured merge cost. Only a wholly avoided fallback saves time. Rounded-up rule times receive credit only for complete microseconds."
    );
    study.metrics["speed_attempts"] = json!(attempts);
    study.metrics["speed_revision"] = json!(revision);
    gate::decide(asked, persist.host_machine(), study, policy, &report, &rows);
    Ok(())
}

#[cfg(test)]
#[path = "speed_tests.rs"]
pub(super) mod tests;
