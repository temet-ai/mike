use serde::Serialize;
use serde_json::{Value, json};

use super::visits::Visit;
use crate::steerer::checklist_point::{Checklist, Status, is_rule, stands_every_turn};
use crate::steerer::fleet::assessment::SETTLED_AT;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Side {
    pub visits: usize,
    pub questions: usize,
    pub settled_asked_again: usize,
    pub input_tokens: i64,
    pub cost_usd: f64,
    pub fired: usize,
    pub latencies_ms: Vec<i32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Difference {
    pub session_id: i64,
    pub request_id: i64,
    pub turn_id: i64,
    pub criterion: String,
    pub their_words: Option<String>,
    pub turn_end: String,
    pub trajectory: String,
    pub recorded: (Status, f64),
    pub continued: (Status, f64),
    pub settled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Fire {
    pub session_id: i64,
    pub request_id: i64,
    pub recorded: bool,
    pub continued: bool,
    pub claims_finished: f64,
    pub flagged: Vec<(String, Status, f64)>,
    pub turn_end: String,
}

impl Fire {
    pub fn of(visit: &Visit, checklist: &Checklist) -> Self {
        let flagged = checklist.flagged();
        Self {
            session_id: visit.session_id,
            request_id: visit.request_id,
            recorded: visit.fires == Some(true),
            continued: checklist.fires(),
            claims_finished: checklist.claims_finished,
            flagged: flagged
                .iter()
                .map(|i| (i.criterion.clone(), i.status, i.probability))
                .collect(),
            turn_end: visit.turn_end().to_owned(),
        }
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Band {
    pub done: usize,
    pub asked_again: usize,
    pub later_missing: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct ThreadReport {
    pub recorded: Side,
    pub continued: Side,
    pub earlier_portions: usize,
    pub failed: usize,
    pub bands: [Band; 5],
    pub differences: Vec<Difference>,
    pub fires: Vec<Fire>,
}

fn can_settle(text: &str) -> bool {
    !is_rule(text) && !stands_every_turn(text)
}

pub fn recorded_side(visits: &[Visit], report: &mut ThreadReport) {
    let mut last: std::collections::HashMap<String, (Status, f64)> = Default::default();
    for visit in visits {
        let criteria = visit.criteria();
        if criteria.is_empty() {
            continue;
        }
        let side = &mut report.recorded;
        side.visits += 1;
        side.questions += criteria.len();
        side.input_tokens += visit.input_tokens();
        side.cost_usd += visit.cost_usd.unwrap_or(0.0);
        side.fired += usize::from(visit.fires == Some(true));
        side.latencies_ms.extend(visit.latency_ms);
        for (index, criterion) in criteria.iter().enumerate() {
            let Some(answer) = visit.recorded(index, criterion.is_rule()) else {
                continue;
            };
            let before = last.insert(criterion.text.clone(), answer);
            if !can_settle(&criterion.text) {
                continue;
            }
            if let Some((Status::Done, p)) = before {
                report.recorded.settled_asked_again += usize::from(p >= SETTLED_AT);
                let band = &mut report.bands[band_of(p)];
                band.asked_again += 1;
                band.later_missing += usize::from(answer.0 == Status::Missing);
            }
            if answer.0 == Status::Done {
                report.bands[band_of(answer.1)].done += 1;
            }
        }
    }
}

fn band_of(probability: f64) -> usize {
    [0.6, 0.7, 0.8, 0.9]
        .iter()
        .filter(|from| probability >= **from)
        .count()
}

pub fn summary(side: &Side) -> Value {
    let mut latencies = side.latencies_ms.clone();
    latencies.sort_unstable();
    let at = |share: usize| latencies.get(latencies.len() * share / 100).copied();
    json!({
        "visits": side.visits, "questions": side.questions,
        "settled_asked_again": side.settled_asked_again,
        "input_tokens": side.input_tokens, "p50_ms": at(50), "p95_ms": at(95),
        "calls": latencies.len(), "cost_usd": side.cost_usd, "fired": side.fired,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visit(request_id: i64, choice: &str, probability: f64) -> Visit {
        Visit {
            session_id: 1,
            request_id,
            turn_id: request_id,
            verdict: json!({}),
            state: Some(json!({"criteria": {"criterion_0": {"text": "It ships."}}})),
            answers: Some(json!({"criterion_0": {
                "choice": choice, "probabilities": {choice: probability}
            }})),
            usage: Some(json!({"input_tokens": 100})),
            latency_ms: Some(500),
            cost_usd: Some(0.001),
            fires: Some(false),
        }
    }

    #[test]
    fn the_recorded_side_counts_settled_goals_asked_again() {
        let visits = [
            visit(1, "done", 0.85),
            visit(2, "missing", 0.6),
            visit(3, "done", 0.65),
            visit(4, "done", 0.95),
        ];
        let mut report = ThreadReport::default();
        recorded_side(&visits, &mut report);
        let side = &report.recorded;
        assert_eq!(
            (side.visits, side.questions, side.input_tokens),
            (4, 4, 400)
        );
        assert_eq!(side.settled_asked_again, 1);
        assert_eq!(
            (report.bands[3].done, report.bands[3].later_missing),
            (1, 1)
        );
        assert_eq!(
            (report.bands[1].asked_again, report.bands[1].later_missing),
            (1, 0)
        );
        assert_eq!(report.bands[4].done, 1);
    }
}
