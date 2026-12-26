use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

use super::learned::{self, Here, Standing};
use super::state::{self, Policy, QUIET_DAYS, Seen, State};
use crate::feature_toggles::FeatureToggles;
use crate::llm::decisions::registry::{POINTS, Point};
use crate::llm::decisions::view::{
    Attempted, Due, FleetMode, InUse, KindShare, Learning, Newest, Traced, Volume,
};
use crate::settings::SettingsOverlay;
use crate::settings::meta_decisions::{FLEET_POINTS, POINTS as SETTINGS, area};
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Share {
    pub right: i64,
    pub total: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Layer {
    pub on: bool,
    pub reason: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AnsweredBy {
    pub kind: &'static str,
    pub name: String,
    pub question_set: String,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Bypass {
    #[serde(skip)]
    pub code: String,
    pub reason: String,
    pub count: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct VolumeShown {
    pub eligible: Option<i64>,
    pub asked: i64,
    pub answered: i64,
    pub applied: i64,
    pub timeouts: i64,
    pub errors: i64,
    pub refused: i64,
    pub by_rule: i64,
    pub reused: i64,
    pub by_fit: i64,
    pub lost: i64,
    pub bypassed: Vec<Bypass>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Time {
    pub calls: i64,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub end_to_end_p50_ms: Option<f64>,
    pub end_to_end_p95_ms: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Labels {
    pub independent: Share,
    pub partial: Share,
    pub claude: Share,
    pub jev: Share,
    pub silence: i64,
    pub own_model: i64,
    pub unknown: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Effects {
    pub recorded: i64,
    pub delivered: i64,
    pub failed: i64,
    pub last_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LearningShown {
    pub examples: i64,
    pub groups: i64,
    pub last_fit_at: Option<DateTime<Utc>>,
    pub last_fit_result: Option<String>,
    pub selected: i64,
    pub loaded_on: Option<i64>,
    pub served: i64,
    pub last_served_at: Option<DateTime<Utc>>,
    pub active: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PointSummary {
    #[serde(flatten)]
    pub def: Point,
    pub label: &'static str,
    pub area: &'static str,
    pub state: State,
    pub why: String,
    pub why_code: &'static str,
    pub policy: Policy,
    pub answered_by: Option<AnsweredBy>,
    pub last_asked_at: Option<DateTime<Utc>>,
    pub last_applied_at: Option<DateTime<Utc>>,
    pub volume: VolumeShown,
    pub time: Time,
    pub labels: Labels,
    pub effects: Effects,
    pub learning: LearningShown,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct States {
    pub learned: usize,
    pub rule: usize,
    pub inactive: usize,
    pub unresolved: usize,
}

#[derive(Debug, Serialize)]
pub struct PointsReport {
    pub generated_at: DateTime<Utc>,
    pub window_days: i64,
    pub layer: Layer,
    pub states: States,
    pub points: Vec<PointSummary>,
}

#[derive(Debug, Clone, Copy)]
pub struct Conditions<'a> {
    pub toggles: &'a FeatureToggles,
    pub settings: &'a SettingsOverlay,
    pub fitted_models: bool,
    pub lesson_model_here: Option<i64>,
    pub now: DateTime<Utc>,
    pub days: i64,
}

impl Conditions<'_> {
    pub fn since(&self) -> DateTime<Utc> {
        self.now - Duration::days(self.days)
    }

    pub fn layer(&self) -> Layer {
        let on = self.toggles.decisions;
        Layer {
            on,
            reason: (!on).then_some("off: the decisions toggle is off"),
        }
    }

    fn asked_by(&self, point: &str) -> Option<(bool, &'static str)> {
        match point {
            "turn_judge" => Some((self.toggles.judge_worker, "The turn judge")),
            "session_judge" => Some((self.toggles.session_judge, "The session judge")),
            "weasel_after" => Some((self.toggles.weasel_intercept, "Stream interception")),
            "log_group" => Some((self.toggles.wright, "Wright")),
            _ => None,
        }
    }

    pub fn policy(&self, point: &str, fleets: &[FleetMode]) -> Policy {
        let fleet = FLEET_POINTS.iter().any(|p| p.point == point);
        let set = self.settings.decisions_point_modes.get(point);
        let mode = set.filter(|_| !fleet).map_or("on", String::as_str);
        let reason = if !self.toggles.decisions {
            Some("All decisions are switched off".to_owned())
        } else if mode == "off" {
            Some("Switched off, so mike does not ask it".to_owned())
        } else {
            self.asked_by(point)
                .filter(|(on, _)| !on)
                .map(|(_, who)| format!("{who} is off, and nothing else asks this point"))
        };
        Policy {
            mode: mode.to_owned(),
            source: if fleet { "fleet" } else { "setting" },
            in_force: reason.is_none(),
            reason,
            exceptions: fleets
                .iter()
                .filter(|f| f.point == point)
                .cloned()
                .collect(),
        }
    }
}

#[derive(Debug, Default)]
pub struct Read {
    pub newest: Vec<Newest>,
    pub volume: Vec<Volume>,
    pub labels: Vec<KindShare>,
    pub learning: Vec<Learning>,
    pub traced: Traced,
    pub due_lately: Vec<Due>,
    pub fleets: Vec<FleetMode>,
    pub uses: InUse,
    pub here: Option<String>,
}

impl Read {
    pub fn here(&self, conditions: &Conditions<'_>) -> Option<Here> {
        Some(Here {
            machine: self.here.clone(),
            lesson_model: conditions.lesson_model_here,
        })
    }
}

pub fn label(point: &str) -> &'static str {
    let settings = SETTINGS.iter().map(|p| (p.point, p.label));
    settings
        .chain(FLEET_POINTS.iter().map(|p| (p.point, p.label)))
        .find(|(name, _)| *name == point)
        .map_or("Decision", |(_, label)| label)
}

pub fn model_name(model: &str) -> &str {
    model.rsplit('/').next().unwrap_or(model)
}

fn answered_by(newest: &Newest) -> AnsweredBy {
    let learned = newest.model == "local/learned";
    AnsweredBy {
        kind: if learned { "learned" } else { "model" },
        name: model_name(&newest.model).to_owned(),
        question_set: newest.question_set.clone(),
        at: newest.asked_at,
    }
}

fn skip_words(code: &str) -> String {
    match code {
        "breaker_open" => "the model was paused after repeated failures".to_owned(),
        "cancelled" => "the caller stopped waiting".to_owned(),
        _ => code.replace('_', " "),
    }
}

fn times(due: &[Due], point: &str, kind: &str) -> i64 {
    let same = due.iter().filter(|d| d.point == point && d.kind == kind);
    same.map(|d| d.times).sum()
}

fn volume_shown(point: &str, volume: &Volume, tried: &Attempted, traced: &Traced) -> VolumeShown {
    let due: Vec<_> = traced.due.iter().filter(|d| d.point == point).collect();
    let mut skipped: BTreeMap<String, i64> = BTreeMap::new();
    for d in &due {
        if !matches!(d.kind.as_str(), "eligible" | "settled_by_rule") {
            let code = d.reason.as_deref().unwrap_or(&d.kind);
            *skipped.entry(code.to_owned()).or_default() += d.times;
        }
    }
    for (code, count) in [
        ("breaker_open", tried.breaker_open),
        ("cancelled", tried.cancelled),
    ] {
        if count > 0 {
            *skipped.entry(code.to_owned()).or_default() += count;
        }
    }
    let mut bypassed: Vec<Bypass> = skipped
        .into_iter()
        .map(|(code, count)| Bypass {
            reason: skip_words(&code),
            code,
            count,
        })
        .collect();
    bypassed.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.reason.cmp(&b.reason)));
    let gaps = traced.gaps.iter().filter(|g| g.point == point);
    VolumeShown {
        eligible: (!due.is_empty()).then(|| due.iter().map(|d| d.times).sum()),
        asked: volume.asked,
        answered: volume.answered,
        applied: volume.applied,
        timeouts: volume.timeouts,
        errors: volume.errors,
        refused: volume.refused,
        by_rule: times(&traced.due, point, "settled_by_rule"),
        reused: tried.reused,
        by_fit: tried.by_fit,
        lost: gaps.map(|g| g.lost).sum(),
        bypassed,
    }
}

fn labels_shown(point: &str, shares: &[KindShare], learning: &Learning) -> Labels {
    let of = |kind: &str| {
        let found = shares.iter().find(|s| s.point == point && s.kind == kind);
        found.map_or_else(Share::default, |s| Share {
            right: s.right,
            total: s.total,
        })
    };
    Labels {
        independent: Share {
            right: learning.right,
            total: learning.checked,
        },
        partial: of("partial"),
        claude: of("claude"),
        jev: of("jev"),
        silence: of("silence").total,
        own_model: of("own_model").total,
        unknown: of("unknown").total,
    }
}

fn effects_shown(point: &str, traced: &Traced) -> Effects {
    let mine = || traced.effects.iter().filter(|e| e.point == point);
    Effects {
        recorded: mine().map(|e| e.recorded).sum(),
        delivered: mine().map(|e| e.delivered).sum(),
        failed: mine().map(|e| e.not_delivered).sum(),
        last_at: mine().map(|e| e.last_at).max(),
    }
}

fn summary(def: Point, conditions: &Conditions<'_>, read: &Read) -> PointSummary {
    let point = def.point;
    let newest = read.newest.iter().find(|n| n.point == point);
    let volume = read.volume.iter().find(|v| v.point == point);
    let volume = volume.cloned().unwrap_or_default();
    let learning = read.learning.iter().find(|l| l.point == point);
    let learning = learning.cloned().unwrap_or_default();
    let tried = read.traced.attempts.iter().find(|a| a.point == point);
    let tried = tried.cloned().unwrap_or_default();
    let policy = conditions.policy(point, &read.fleets);
    let shown = volume_shown(point, &volume, &tried, &read.traced);
    let lately = conditions.now - Duration::days(QUIET_DAYS);
    let due_lately = read.due_lately.iter().any(|d| d.point == point);
    let seen = Seen {
        ever_asked: newest.is_some() || due_lately,
        asked_lately: newest.is_some_and(|n| n.asked_at >= lately) || due_lately,
        by_rule: times(&read.due_lately, point, "settled_by_rule"),
        asked: times(&read.due_lately, point, "eligible"),
    };
    let standing: Standing = learned::standing(point, &read.uses, conditions.fitted_models);
    let fitted = (&standing, conditions.fitted_models);
    let (state, why) = state::of(&def, &policy, seen, &learning, fitted);
    let mut answers = newest.map(answered_by);
    if let (State::Rule, Some(answers)) = (state, answers.as_mut()) {
        answers.kind = "rule";
    }
    PointSummary {
        def,
        label: label(point),
        area: area(point),
        state,
        why: why.text,
        why_code: why.code,
        policy,
        answered_by: answers,
        last_asked_at: newest.map(|n| n.asked_at).max(standing.last_served_at),
        last_applied_at: newest.and_then(|n| n.applied_at),
        time: Time {
            calls: volume.timed,
            p50_ms: volume.p50_ms,
            p95_ms: volume.p95_ms,
            end_to_end_p50_ms: tried.p50_ms,
            end_to_end_p95_ms: tried.p95_ms,
        },
        labels: labels_shown(point, &read.labels, &learning),
        effects: effects_shown(point, &read.traced),
        volume: shown,
        learning: LearningShown {
            examples: learning.examples,
            groups: learning.groups,
            last_fit_at: learning.last_fit_at,
            last_fit_result: learning.last_fit_decision,
            selected: standing.selected,
            loaded_on: standing.loaded_on,
            served: standing.served,
            last_served_at: standing.last_served_at,
            active: standing.active,
        },
    }
}

pub fn report(conditions: &Conditions<'_>, read: &Read) -> PointsReport {
    let points: Vec<PointSummary> = POINTS
        .iter()
        .map(|def| summary(*def, conditions, read))
        .collect();
    let count = |state: State| points.iter().filter(|p| p.state == state).count();
    PointsReport {
        generated_at: conditions.now,
        window_days: conditions.days,
        layer: conditions.layer(),
        states: States {
            learned: count(State::Learned),
            rule: count(State::Rule),
            inactive: count(State::Inactive),
            unresolved: count(State::Unresolved),
        },
        points,
    }
}

async fn read(
    persist: &PersistHandle,
    conditions: &Conditions<'_>,
    points: &[&str],
) -> Result<Read, PersistError> {
    let store = crate::llm::decisions::store(persist);
    let since = conditions.since();
    let lately = conditions.now - Duration::days(QUIET_DAYS);
    let asked = async {
        let newest = store.newest_by_point(points).await?;
        let volume = store.volume_by_point(since, &newest).await?;
        Ok((newest, volume))
    };
    let ((newest, volume), labels, learning, traced, due_lately, fleets, uses, here) = tokio::try_join!(
        asked,
        store.label_shares(since, points),
        store.learning_by_point(since, points),
        store.traced_by_point(since, points),
        store.due_by_point(lately, points),
        store.fleet_modes(),
        store.fits_in_use((since, lately), points),
        store.own_machine(),
    )?;
    Ok(Read {
        newest,
        volume,
        labels,
        learning,
        traced,
        due_lately,
        fleets,
        uses,
        here,
    })
}

pub async fn load(
    persist: &PersistHandle,
    conditions: &Conditions<'_>,
) -> Result<PointsReport, PersistError> {
    let points: Vec<&str> = POINTS.iter().map(|p| p.point).collect();
    let read = read(persist, conditions, &points).await?;
    Ok(report(conditions, &read))
}

pub(super) async fn load_one(
    persist: &PersistHandle,
    conditions: &Conditions<'_>,
    def: Point,
) -> Result<(PointSummary, Read), PersistError> {
    let read = read(persist, conditions, &[def.point]).await?;
    Ok((summary(def, conditions, &read), read))
}

#[cfg(test)]
#[path = "summary_tests.rs"]
mod tests;
