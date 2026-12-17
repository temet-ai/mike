use super::thread_report::{Difference, Fire, ThreadReport, recorded_side};
use super::visits::Visit;
use crate::llm::decisions::point::Asked;
use crate::llm::decisions::record::CallResult;
use crate::llm::decisions::{DecisionRequest, DecisionResponse};
use crate::llm::{LlmError, OpenRouterClient};
use crate::steerer::checklist_point::questions::{QUESTION_SET, questions};
use crate::steerer::checklist_point::state::state;
use crate::steerer::checklist_point::{
    Criterion, Evidence, Part, compose, earlier_turns, intake_criteria,
};
use crate::steerer::fleet::assessment::fold::{Opening, Seen, Writing};
use crate::steerer::fleet::assessment::reading::Portion;
use crate::steerer::fleet::assessment::{Assessment, Source};
use crate::steerer::verifier::written_by_the_operator;
use crate::store::persistence::steerer_repo::SteererPersist as _;
use crate::store::persistence::unread_calls::{JudgedRequest, UnreadWindow};
use crate::store::persistence::{PersistError, PersistHandle};

const RATE_WAIT: std::time::Duration = std::time::Duration::from_millis(500);
const RATE_WAITS: usize = 600;

pub struct Walk<'a> {
    pub db: &'a PersistHandle,
    pub jev: &'a OpenRouterClient,
    pub assessment: Assessment,
    read: Vec<i64>,
    started: bool,
}

struct Reply {
    asked: Asked,
    tokens: i64,
    latency_ms: i32,
}

impl<'a> Walk<'a> {
    pub fn new(db: &'a PersistHandle, jev: &'a OpenRouterClient) -> Self {
        Self {
            db,
            jev,
            assessment: Assessment::default(),
            read: Vec::new(),
            started: false,
        }
    }

    async fn decide(
        &self,
        request: &DecisionRequest,
    ) -> (CallResult, Result<DecisionResponse, LlmError>) {
        let (_, call, result) = self.jev.decide_unrecorded(request).await;
        (call, result)
    }

    async fn ask(&self, criteria: &[Criterion], evidence: &Evidence<'_>) -> Reply {
        let request = DecisionRequest {
            model: self.jev.model().to_owned(),
            state: state(criteria, evidence),
            questions: questions(criteria, evidence.part),
        };
        let (mut call, mut result) = self.decide(&request).await;
        for _ in 0..RATE_WAITS {
            if !matches!(result, Err(LlmError::RateLimited { .. })) {
                break;
            }
            tokio::time::sleep(RATE_WAIT).await;
            (call, result) = self.decide(&request).await;
        }
        let latency_ms = call.latency_ms.unwrap_or(0);
        match result {
            Ok(response) => Reply {
                tokens: response.usage.prompt_tokens.unwrap_or(0).into(),
                latency_ms,
                asked: Asked {
                    cost_usd: response.usage.cost_usd,
                    expected: request.questions.len(),
                    answers: response.answers,
                    ..Asked::default()
                },
            },
            Err(error) => {
                tracing::warn!(%error, "verifier replay: Jev did not answer");
                Reply {
                    asked: Asked::failed_with(&error.to_string()),
                    tokens: 0,
                    latency_ms,
                }
            }
        }
    }

    pub async fn judged(&self, visit: &Visit) -> Result<JudgedRequest, PersistError> {
        self.db
            .steerer()
            .fetch_judged_request(visit.request_id, visit.session_id, Some(visit.turn_id))
            .await?
            .ok_or_else(|| PersistError::DataInvariant("the judged request is gone".into()))
    }

    async fn criteria(
        &self,
        visit: &Visit,
        judged: &JudgedRequest,
    ) -> Result<Vec<Criterion>, PersistError> {
        let map = self
            .db
            .steerer()
            .fetch_acceptance_criteria_as_of(visit.session_id, judged.completed_at)
            .await?;
        let written = map.as_ref().map(intake_criteria).unwrap_or_default();
        let mut criteria = visit.criteria();
        for criterion in &mut criteria {
            criterion.inferred = written
                .iter()
                .any(|w| w.inferred && w.text.ends_with(criterion.text.as_str()));
        }
        Ok(criteria)
    }

    pub async fn open(
        &mut self,
        visit: &Visit,
        criteria: &[Criterion],
        judged: &JudgedRequest,
    ) -> Result<(), PersistError> {
        if !self.started {
            self.assessment = Assessment::starting(judged.first_request, judged.first_at);
            self.started = true;
        }
        let asks = written_by_the_operator(
            self.db
                .steerer()
                .fetch_ask_ledger_as_of(visit.session_id, judged.completed_at, 30)
                .await?,
        );
        let corrections = asks.iter().filter(|ask| ask.kind == "correction");
        self.assessment.open(
            criteria,
            &Opening {
                input: visit.request_id,
                rubric: QUESTION_SET,
                corrected_by: corrections.map(|ask| ask.id).max(),
                newest_ask: asks.iter().map(|ask| ask.id).max(),
            },
        );
        Ok(())
    }

    pub async fn portion(
        &mut self,
        visit: &Visit,
        judged: &JudgedRequest,
    ) -> Result<Portion, PersistError> {
        let later: Vec<i64> = self.assessment.later.iter().map(|p| p.call).collect();
        let due = self.assessment.due_later(judged.id);
        let rows = self
            .db
            .steerer()
            .fetch_unread_calls(&UnreadWindow {
                session_id: visit.session_id,
                judged: (judged.id, judged.completed_at),
                from_request: self.assessment.from_request,
                seen_at: self.assessment.seen_at,
                read: &self.read,
                later: &later,
                due: &due,
            })
            .await?;
        let portion = self.assessment.read(rows, (judged.id, judged.completed_at));
        self.read.extend(&portion.read);
        Ok(portion)
    }

    pub fn seen(visit: &Visit, earlier_part: bool) -> Seen {
        Seen {
            input: visit.request_id,
            turn_id: Some(visit.turn_id),
            request_id: visit.request_id,
            source: Source::Input(visit.request_id),
            earlier_part,
        }
    }

    pub fn close(&mut self, visit: &Visit) {
        self.assessment.turn_id = Some(visit.turn_id);
        self.assessment.version += 1;
    }

    async fn judge_part(
        &mut self,
        visit: &Visit,
        criteria: &[Criterion],
        evidence: &Evidence<'_>,
        report: &mut ThreadReport,
    ) -> Option<f64> {
        let open = self.assessment.to_ask(criteria);
        if open.is_empty() {
            return Some(0.0);
        }
        let reply = self.ask(&open, evidence).await;
        let side = &mut report.continued;
        side.questions += open.len();
        side.input_tokens += reply.tokens;
        side.cost_usd += reply.asked.cost_usd.unwrap_or(0.0);
        side.latencies_ms.push(reply.latency_ms);
        let Some(checklist) = compose(&reply.asked, &open) else {
            report.failed += 1;
            return None;
        };
        let answers = self.assessment.answered_to(&checklist);
        let seen = Self::seen(visit, evidence.part == Part::Earlier);
        self.assessment.answer(&answers, &seen);
        Some(checklist.claims_finished)
    }

    pub async fn visit(
        &mut self,
        visit: &Visit,
        report: &mut ThreadReport,
    ) -> Result<(), PersistError> {
        let judged = self.judged(visit).await?;
        let criteria = self.criteria(visit, &judged).await?;
        self.open(visit, &criteria, &judged).await?;
        let portion = loop {
            let portion = self.portion(visit, &judged).await?;
            if !portion.more {
                break portion;
            }
            report.earlier_portions += 1;
            let evidence = Evidence {
                part: Part::Earlier,
                trajectory: &portion.text,
                turn_end: "",
                earlier_turns: &[],
            };
            self.judge_part(visit, &criteria, &evidence, report).await;
            self.assessment.version += 1;
        };
        if let Some(written) = visit.written() {
            let writing = Writing {
                shown: &portion.shown,
                may_add: criteria.is_empty(),
                keep_text: true,
            };
            let seen = Self::seen(visit, false);
            self.assessment.write(&written, &seen, &writing);
            self.close(visit);
            return Ok(());
        }
        let after = self.assessment.turn_id.unwrap_or(0);
        let earlier = earlier_turns(self.db.pool(), visit.session_id, (after, visit.turn_id)).await;
        let evidence = Evidence {
            part: Part::Last,
            trajectory: &portion.text,
            turn_end: visit.turn_end(),
            earlier_turns: &earlier,
        };
        let claims = self.judge_part(visit, &criteria, &evidence, report).await;
        if let Some(claims) = claims {
            let fires = self.assessment.checklist(&criteria, claims).fires();
            report.continued.visits += 1;
            report.continued.fired += usize::from(fires);
            if fires || visit.fires == Some(true) {
                report.fires.push(Fire::of(
                    visit,
                    &self.assessment.checklist(&criteria, claims),
                ));
            }
            self.compare(visit, &criteria, report);
        }
        self.close(visit);
        Ok(())
    }

    fn compare(&self, visit: &Visit, criteria: &[Criterion], report: &mut ThreadReport) {
        let now = self.assessment.checklist(criteria, 0.0);
        for (index, criterion) in criteria.iter().enumerate() {
            let Some(recorded) = visit.recorded(index, criterion.is_rule()) else {
                continue;
            };
            let Some(item) = now.items.iter().find(|i| i.criterion == criterion.text) else {
                continue;
            };
            if item.status == recorded.0 {
                continue;
            }
            report.differences.push(Difference {
                session_id: visit.session_id,
                request_id: visit.request_id,
                turn_id: visit.turn_id,
                criterion: criterion.text.clone(),
                their_words: criterion.context.clone(),
                turn_end: visit.turn_end().to_owned(),
                trajectory: visit.trajectory().to_owned(),
                recorded,
                continued: (item.status, item.probability),
                settled: !self
                    .assessment
                    .to_ask(criteria)
                    .iter()
                    .any(|open| open.text == criterion.text),
            });
        }
    }
}

pub async fn replay_threads(
    db: &PersistHandle,
    jev: &OpenRouterClient,
    sessions: &[Vec<Visit>],
    max_usd: f64,
) -> ThreadReport {
    let mut report = ThreadReport::default();
    for visits in sessions {
        if report.continued.cost_usd >= max_usd {
            tracing::warn!(max_usd, "verifier replay: the spend limit is reached");
            break;
        }
        recorded_side(visits, &mut report);
        replay_session(&mut Walk::new(db, jev), visits, &mut report).await;
    }
    report
}

async fn replay_session(walk: &mut Walk<'_>, visits: &[Visit], report: &mut ThreadReport) {
    for visit in visits {
        if let Err(error) = walk.visit(visit, report).await {
            tracing::warn!(request_id = visit.request_id, %error, "verifier replay: visit skipped");
            report.failed += 1;
        }
    }
}
