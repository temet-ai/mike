use chrono::{DateTime, Utc};
use serde::Serialize;

use super::all;
use super::words::{Code, Name};
use crate::decisions_view::detail::PointDetail;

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
pub struct EvidencePart {
    training: Vec<Examples>,
    moves: Vec<Moved>,
    reviews: Vec<Reviewed>,
}

pub fn evidence(of: &PointDetail) -> EvidencePart {
    EvidencePart {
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
