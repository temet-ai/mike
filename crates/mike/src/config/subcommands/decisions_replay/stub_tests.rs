use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::{DateTime, TimeZone, Utc};

use super::correction;
use super::jev::{Jev, Reply, Source};
use super::turn_judge;
use crate::analysis::exchange::Exchange;
use crate::analysis::judge::evidence::TurnEvidence;
use crate::analysis::judge::input_v2::{JudgeTurnContext, Stopped};
use crate::llm::decisions::{Answer, DecisionRequest, Question};
use crate::store::persistence::decisions_replay::{CorrectionItem, TurnJudgeItem};
use crate::wire::genuine::PromptAuthor;

pub(super) enum Mode {
    Answer(f64),
    Fail,
}

pub(super) struct Stub {
    pub mode: Mode,
    pub calls: AtomicUsize,
}

impl Stub {
    pub(super) fn new(mode: Mode) -> Self {
        Self {
            mode,
            calls: AtomicUsize::new(0),
        }
    }

    pub(super) fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl Jev for Stub {
    fn model(&self) -> &str {
        "stub-jev"
    }

    async fn ask(&self, _: Source, request: &DecisionRequest) -> Reply {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match self.mode {
            Mode::Answer(noul) => answered(request, noul),
            Mode::Fail => Reply::Failed("timeout".to_owned()),
        }
    }
}

fn answered(request: &DecisionRequest, noul: f64) -> Reply {
    Reply::Answered {
        model: "stub-jev-served".to_owned(),
        answers: request
            .questions
            .iter()
            .map(|(key, question)| {
                let answer = match question {
                    Question::Choice { criteria, .. } => Answer::Choice {
                        choice: criteria.keys().next().cloned().unwrap_or_default(),
                        probabilities: BTreeMap::new(),
                        confidence: None,
                    },
                    _ => Answer::Noul {
                        noul,
                        confidence: None,
                    },
                };
                (key.clone(), answer)
            })
            .collect::<BTreeMap<_, _>>(),
        cost_usd: Some(0.001),
        latency_ms: Some(120),
    }
}

pub(super) fn at() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 1, 9, 0, 0)
        .single()
        .unwrap_or_default()
}

pub(super) fn correction_ready(id: i64, kind: &str, keyword: Option<&str>) -> correction::Ready {
    correction::Ready {
        item: CorrectionItem {
            entry_id: id,
            session_id: 1,
            request_id: id + 100,
            kind: kind.to_owned(),
            keyword_kind: keyword.map(str::to_owned),
            content: "that is not what I asked".to_owned(),
            created_at: at(),
        },
        exchange: Exchange {
            turn_id: id,
            request: "fix the parser".to_owned(),
            answer: Some("Done, the parser is fixed.".to_owned()),
            ..Exchange::default()
        },
    }
}

pub(super) fn turn_judge_ready(outcome: &str, next: Option<&str>) -> turn_judge::Ready {
    turn_judge::Ready {
        item: TurnJudgeItem {
            turn_id: 5,
            session_id: 1,
            closed_at: at(),
            outcome: outcome.to_owned(),
            gold_reaction: Some("corrected".to_owned()),
            gold_delivery: Some("shipped".to_owned()),
            live_reaction: Some("accepted".to_owned()),
            live_delivery: Some("delivered".to_owned()),
            live_legacy_label: None,
            live_confidence: Some(0.8),
        },
        turn: turn_judge::ReadyTurn {
            context: JudgeTurnContext {
                turn_id: 5,
                session_id: 1,
                asker: PromptAuthor::Person,
                user_prompt: "fix the parser".to_owned(),
                final_answer: Some("Fixed it and ran the tests.".to_owned()),
                missing_answer: None,
                last_words: None,
                tool_call_count: 4,
                tool_error_count: 0,
                next_genuine_request_id: next.map(|_| 9),
                next_genuine_text: next.map(str::to_owned),
                next_genuine_at: None,
                closed_at: at(),
                stopped: Stopped::default(),
            },
            evidence: TurnEvidence::default(),
        },
    }
}
