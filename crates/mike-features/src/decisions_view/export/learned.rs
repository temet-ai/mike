use chrono::{DateTime, Utc};
use serde::Serialize;

use super::all;
use super::words::{Code, Computers, Name};
use crate::decisions_view::curve::{Step, TestedOn};
use crate::decisions_view::detail::{FitShown, PointDetail};
use crate::decisions_view::learned::Requirement;
use crate::decisions_view::summary::Share;

#[derive(Debug, Serialize)]
struct Examples {
    question_set: Name,
    axis: Name,
    source: Name,
    writer: Code,
    role: Code,
    answer: Code,
    examples: i64,
    groups: i64,
    answered: i64,
    answered_right: i64,
}

#[derive(Debug, Serialize)]
struct Needed {
    question_set: Name,
    axis: Name,
    phase: &'static str,
    what: &'static str,
    have: Option<i64>,
    want: Option<i64>,
}

#[derive(Debug, Serialize)]
struct Learned {
    percent: i64,
    cases: i64,
    groups: i64,
    right: Option<i64>,
    tested: Option<i64>,
    tested_groups: Option<i64>,
    tested_whole: Option<i64>,
    right_if_same: Option<i64>,
    best_fixed: Option<i64>,
    log_loss: Option<f64>,
}

#[derive(Debug, Serialize)]
struct Fitted {
    id: i64,
    question_set: Name,
    axis: Name,
    at: DateTime<Utc>,
    result: Code,
    model: Option<i64>,
    compared_with: Option<i64>,
    before: Option<Share>,
    after: Option<Share>,
    gain_low: Option<f64>,
    gain_high: Option<f64>,
    train: Option<i32>,
    calibration: Option<i32>,
    test: Option<i32>,
    tested_on: Option<TestedOn>,
    curve: Vec<Learned>,
    needs: Vec<Needed>,
}

#[derive(Debug, Serialize)]
struct Changed {
    question_set: Name,
    axis: Name,
    model: Option<i64>,
    previous: Option<i64>,
    cause: Code,
    at: DateTime<Utc>,
    in_force: bool,
}

#[derive(Debug, Serialize)]
struct Chosen {
    question_set: Name,
    axis: Name,
    model: i64,
    since: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
struct Loaded {
    computer: usize,
    question_set: Name,
    axis: Name,
    status: Option<Code>,
    model: Option<i64>,
    served: i64,
    served_model: Option<i64>,
    last_served_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize)]
struct Moved {
    part: Name,
    from: Name,
    to: Name,
    labels: Option<i32>,
    from_right: Option<i32>,
    to_right: Option<i32>,
    difference_low: Option<f64>,
    difference_high: Option<f64>,
    at: DateTime<Utc>,
    in_force: bool,
    reverses: bool,
}

#[derive(Debug, Serialize)]
struct Reviewed {
    axis: Name,
    state: Code,
    cause: Code,
    assisted: bool,
    at: DateTime<Utc>,
    checked_after: i64,
    right_after: i64,
}

#[derive(Debug, Serialize)]
pub struct LearnedPart {
    training: Vec<Examples>,
    needs: Vec<Needed>,
    fits: Vec<Fitted>,
    changes: Vec<Changed>,
    fitted_models_on: bool,
    chosen: Vec<Chosen>,
    loaded: Vec<Loaded>,
    moves: Vec<Moved>,
    reviews: Vec<Reviewed>,
}

fn needed(need: &Requirement) -> Needed {
    Needed {
        question_set: Name::of(&need.variant),
        axis: Name::of(&need.axis),
        phase: need.phase,
        what: need.what,
        have: need.have,
        want: need.want,
    }
}

fn learned_from(step: &Step) -> Learned {
    Learned {
        percent: step.percent,
        cases: step.cases,
        groups: step.groups,
        right: step.right,
        tested: step.tested,
        tested_groups: step.tested_groups,
        tested_whole: step.tested_whole,
        right_if_same: step.right_if_same,
        best_fixed: step.best_fixed,
        log_loss: step.log_loss,
    }
}

fn fitted(shown: &FitShown) -> Fitted {
    let fit = &shown.fit;
    Fitted {
        id: fit.id,
        question_set: Name::of(&fit.variant),
        axis: Name::of(&fit.axis),
        at: fit.at,
        result: Code::of(&fit.decision),
        model: fit.artifact_id,
        compared_with: fit.compared_with,
        before: shown.before,
        after: shown.after,
        gain_low: shown.gain_low,
        gain_high: shown.gain_high,
        train: fit.train,
        calibration: fit.calibration,
        test: fit.test,
        tested_on: shown.tested_on,
        curve: all(&shown.curve, learned_from),
        needs: all(&shown.requirements, needed),
    }
}

pub fn learned(of: &PointDetail, computers: &Computers<'_>) -> LearnedPart {
    LearnedPart {
        training: all(&of.training, |t| Examples {
            question_set: Name::of(&t.variant),
            axis: Name::of(&t.axis),
            source: Name::of(&t.source),
            writer: Code::of(&t.writer),
            role: Code::of(&t.role),
            answer: Code::answer(&t.target),
            examples: t.examples,
            groups: t.groups,
            answered: t.answered,
            answered_right: t.answered_right,
        }),
        needs: all(&of.needs, needed),
        fits: all(&of.fits, fitted),
        changes: all(&of.activations, |a| Changed {
            question_set: Name::of(&a.variant),
            axis: Name::of(&a.axis),
            model: a.artifact_id,
            previous: a.previous_id,
            cause: Code::of(&a.cause),
            at: a.at,
            in_force: a.in_force,
        }),
        fitted_models_on: of.learned.switched_on,
        chosen: all(&of.learned.selected, |s| Chosen {
            question_set: Name::of(&s.variant),
            axis: Name::of(&s.axis),
            model: s.model,
            since: s.since,
        }),
        loaded: all(&of.learned.machines, |m| Loaded {
            computer: computers.number(&m.machine),
            question_set: Name::of(&m.variant),
            axis: Name::of(&m.axis),
            status: m.loaded.as_deref().map(Code::of),
            model: m.loaded_model,
            served: m.served,
            served_model: m.served_model,
            last_served_at: m.last_served_at,
        }),
        moves: all(&of.moves, |m| Moved {
            part: Name::of(&m.moved.part),
            from: Name::of(&m.moved.from_answerer),
            to: Name::of(&m.moved.to_answerer),
            labels: m.moved.labels,
            from_right: m.moved.from_right,
            to_right: m.moved.to_right,
            difference_low: m.moved.difference_low,
            difference_high: m.moved.difference_high,
            at: m.moved.moved_at,
            in_force: m.in_force,
            reverses: m.reverses,
        }),
        reviews: all(&of.reviews, |r| Reviewed {
            axis: Name::of(&r.axis),
            state: Code::of(&r.state),
            cause: Code::of(&r.cause),
            assisted: r.assisted,
            at: r.at,
            checked_after: r.checked_after,
            right_after: r.right_after,
        }),
    }
}
