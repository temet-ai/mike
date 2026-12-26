mod learned;
mod words;

use chrono::{DateTime, Utc};
use serde::Serialize;

use self::learned::{LearnedPart, learned};
use self::words::{Code, Computers, Name};
use super::detail::PointDetail;
use super::state::State;
use super::summary::{Effects, Labels, PointSummary, PointsReport, States, Time};

const FORMAT: &str = "mike-decisions-export-v2";
#[derive(Debug, Serialize)]
struct Counted {
    what: Code,
    count: i64,
}

#[derive(Debug, Serialize)]
struct Volume {
    eligible: Option<i64>,
    asked: i64,
    answered: i64,
    applied: i64,
    timeouts: i64,
    errors: i64,
    refused: i64,
    by_rule: i64,
    reused: i64,
    by_fit: i64,
    lost: i64,
    bypassed: Vec<Counted>,
}

#[derive(Debug, Serialize)]
struct Learning {
    examples: i64,
    groups: i64,
    last_fit_at: Option<DateTime<Utc>>,
    last_fit_result: Option<Code>,
    selected: i64,
    loaded_on: Option<i64>,
    served: i64,
    last_served_at: Option<DateTime<Utc>>,
    active: i64,
}

#[derive(Debug, Serialize)]
struct Answerer {
    kind: &'static str,
    model: Name,
    question_set: Name,
    at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
struct PointRow {
    point: &'static str,
    label: &'static str,
    area: &'static str,
    state: State,
    why: &'static str,
    mode: Code,
    set_by: &'static str,
    in_force: bool,
    fleets_that_differ: usize,
    answered_by: Option<Answerer>,
    last_asked_at: Option<DateTime<Utc>>,
    last_applied_at: Option<DateTime<Utc>>,
    volume: Volume,
    time: Time,
    labels: Labels,
    effects: Effects,
    learning: Learning,
}

#[derive(Debug, Serialize)]
struct Calls {
    #[serde(skip_serializing_if = "Option::is_none")]
    question_set: Option<Name>,
    #[serde(skip_serializing_if = "Option::is_none")]
    computer: Option<usize>,
    model: Name,
    calls: i64,
    answered: Option<i64>,
    p50_ms: Option<f64>,
    p95_ms: Option<f64>,
    last_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
struct Failed {
    outcome: Code,
    count: i64,
    last_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
struct Used {
    consumer: Code,
    action: Code,
    recorded: i64,
    delivered: i64,
    not_delivered: i64,
    overridden: i64,
}

#[derive(Debug, Serialize)]
struct Labelled {
    group: &'static str,
    source: Name,
    writer: Code,
    whole_point: bool,
    right: i64,
    wrong: i64,
}

#[derive(Debug, Serialize)]
struct Prompts {
    computer: usize,
    at_step: bool,
    prompts: i64,
    in_time: i64,
    half_reported: i64,
    skipped: i64,
    lessons_in_time: i64,
    p50_ms: Option<f64>,
    p95_ms: Option<f64>,
}

#[derive(Debug, Serialize)]
struct Detail {
    point: &'static str,
    answering_since: Option<DateTime<Utc>>,
    earlier: Option<Calls>,
    versions: Vec<Calls>,
    computers: Vec<Calls>,
    failures: Vec<Failed>,
    uses: Vec<Used>,
    label_sources: Vec<Labelled>,
    prompt_times: Vec<Prompts>,
    #[serde(flatten)]
    learned: LearnedPart,
}

#[derive(Debug, Serialize)]
pub struct Export {
    format: &'static str,
    generated_at: DateTime<Utc>,
    window_days: i64,
    decisions_on: bool,
    states: States,
    points: Vec<PointRow>,
    details: Vec<Detail>,
}

impl Export {
    pub fn of(report: &PointsReport, details: &[PointDetail]) -> Self {
        let computers = Computers::in_all(details);
        Self {
            format: FORMAT,
            generated_at: report.generated_at,
            window_days: report.window_days,
            decisions_on: report.layer.on,
            states: report.states.clone(),
            points: report.points.iter().map(point_row).collect(),
            details: details.iter().map(|d| detail(d, &computers)).collect(),
        }
    }
}

fn all<T, R>(rows: &[T], shown: impl Fn(&T) -> R) -> Vec<R> {
    rows.iter().map(shown).collect()
}

fn point_row(point: &PointSummary) -> PointRow {
    let (volume, learning) = (&point.volume, &point.learning);
    PointRow {
        point: point.def.point,
        label: point.label,
        area: point.area,
        state: point.state,
        why: point.why_code,
        mode: Code::of(&point.policy.mode),
        set_by: point.policy.source,
        in_force: point.policy.in_force,
        fleets_that_differ: point.policy.exceptions.len(),
        answered_by: point.answered_by.as_ref().map(|by| Answerer {
            kind: by.kind,
            model: Name::of(&by.name),
            question_set: Name::of(&by.question_set),
            at: by.at,
        }),
        last_asked_at: point.last_asked_at,
        last_applied_at: point.last_applied_at,
        volume: Volume {
            eligible: volume.eligible,
            asked: volume.asked,
            answered: volume.answered,
            applied: volume.applied,
            timeouts: volume.timeouts,
            errors: volume.errors,
            refused: volume.refused,
            by_rule: volume.by_rule,
            reused: volume.reused,
            by_fit: volume.by_fit,
            lost: volume.lost,
            bypassed: all(&volume.bypassed, |b| Counted {
                what: Code::of(&b.code),
                count: b.count,
            }),
        },
        time: point.time.clone(),
        labels: point.labels.clone(),
        effects: point.effects.clone(),
        learning: Learning {
            examples: learning.examples,
            groups: learning.groups,
            last_fit_at: learning.last_fit_at,
            last_fit_result: learning.last_fit_result.as_deref().map(Code::of),
            selected: learning.selected,
            loaded_on: learning.loaded_on,
            served: learning.served,
            last_served_at: learning.last_served_at,
            active: learning.active,
        },
    }
}

fn detail(of: &PointDetail, computers: &Computers<'_>) -> Detail {
    Detail {
        point: of.summary.def.point,
        answering_since: of.answering_since,
        earlier: of.earlier.as_ref().map(|e| Calls {
            question_set: None,
            computer: None,
            model: Name::of(&e.model),
            calls: e.calls,
            answered: None,
            p50_ms: e.p50_ms,
            p95_ms: e.p95_ms,
            last_at: e.last_at,
        }),
        versions: all(&of.versions, |v| Calls {
            question_set: Some(Name::of(&v.question_set)),
            computer: None,
            model: Name::of(&v.model),
            calls: v.calls,
            answered: Some(v.answered),
            p50_ms: v.p50_ms,
            p95_ms: v.p95_ms,
            last_at: v.last_at,
        }),
        computers: all(&of.machines, |m| Calls {
            question_set: None,
            computer: Some(computers.number(&m.machine)),
            model: Name::of(&m.model),
            calls: m.calls,
            answered: Some(m.answered),
            p50_ms: m.p50_ms,
            p95_ms: m.p95_ms,
            last_at: m.last_at,
        }),
        failures: all(&of.failures, |f| Failed {
            outcome: Code::of(&f.outcome),
            count: f.count,
            last_at: f.last_at,
        }),
        uses: all(&of.uses, |u| Used {
            consumer: Code::of(&u.consumer),
            action: Code::of(&u.action),
            recorded: u.recorded,
            delivered: u.delivered,
            not_delivered: u.not_delivered,
            overridden: u.overridden,
        }),
        label_sources: all(&of.label_sources, |l| Labelled {
            group: l.group,
            source: Name::of(&l.source.source),
            writer: Code::of(&l.source.writer),
            whole_point: l.source.whole_point,
            right: l.source.right,
            wrong: l.source.wrong,
        }),
        prompt_times: all(&of.prompt_times, |p| Prompts {
            computer: computers.number(&p.machine),
            at_step: p.at_step,
            prompts: p.prompts,
            in_time: p.in_time,
            half_reported: p.half_reported,
            skipped: p.skipped,
            lessons_in_time: p.lessons_in_time,
            p50_ms: p.p50_ms,
            p95_ms: p.p95_ms,
        }),
        learned: learned(of, computers),
    }
}
