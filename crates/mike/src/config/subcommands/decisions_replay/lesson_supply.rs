use std::collections::BTreeMap;

use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use super::jev::{Jev, Reply, Source};
use super::kept::{Keeps, Output};
use super::lesson_supply_counts::{Given, Pair, Report, Verdict};
use crate::lesson_delivery::prompt_context::PromptContext;
use crate::lesson_situation::{has_situation, last_part};
use crate::llm::decisions::DecisionRequest;
use crate::llm::decisions::point::Asked;
use crate::llm::decisions::text::tail_chars;
use crate::memory_keeper::resolve_text::typed_words;
use crate::reminders::supply_floor::questions::{POINT, QUESTION_SET, questions};
use crate::reminders::supply_floor::state::{both_ends, state};
use crate::reminders::supply_floor::{Candidate, compose};
use crate::store::persistence::PersistHandle;

const DAYS: i64 = 14;
const CUT_AT: usize = 1_500;
const WRAPPER_LEAD: &str = "sent a message:";
const FAILURES_IN_A_ROW: usize = 10;

const SUPPLIES: &str = "SELECT i.id AS item_id, i.session_id, i.lesson_id, i.supplied_at, i.item_text,
       k.code AS kind, p.project_path, v.verdict,
       EXISTS (SELECT 1 FROM memory.lesson_relations r
                 JOIN memory.lesson_relation_kinds rk ON rk.id = r.kind_id AND rk.code = 'supersedes'
                 JOIN memory.lesson_relation_statuses rs ON rs.id = r.status_id AND rs.code = 'confirmed'
                WHERE r.from_lesson_id = l.id AND r.decided_by = 'project_review') AS by_review,
       t.user_prompt, call.id AS record_id, call.state
  FROM memory.supplied_items i
  JOIN decisions.independent_supply_verdicts v ON v.supplied_item_id = i.id
  JOIN memory.lessons l ON l.id = i.lesson_id
  JOIN memory.lesson_kinds k ON k.id = l.kind_id
  JOIN projects.projects p ON p.id = l.project_id
  JOIN requests.requests q ON q.id = i.request_id
  LEFT JOIN memory.operator_turns t ON t.id = q.operator_turn_id
  LEFT JOIN LATERAL (
       SELECT r.id, r.state
         FROM decisions.records r
        WHERE r.point = 'lesson_supply' AND r.session_id = i.session_id
          AND r.created_at <= i.supplied_at + interval '1 minute'
          AND jsonb_exists(r.state -> 'lessons', i.lesson_id::text)
          AND r.text_withdrawn_at IS NULL
        ORDER BY r.created_at DESC, r.id DESC
        LIMIT 1) call ON true
 WHERE i.item_kind = 'lesson' AND i.route <> 'standing' AND i.supplied_at >= $1
   AND decisions.replay_may_read_session(i.session_id)
   AND decisions.learning_origin_now('lesson', i.lesson_id::text) IS NOT NULL
 ORDER BY i.session_id, i.lesson_id, i.supplied_at, i.id";

#[derive(Debug, Clone, sqlx::FromRow)]
pub(super) struct Supply {
    pub item_id: i64,
    pub session_id: i64,
    pub lesson_id: i64,
    pub supplied_at: DateTime<Utc>,
    pub item_text: String,
    pub kind: String,
    pub project_path: String,
    pub verdict: String,
    pub by_review: bool,
    pub user_prompt: Option<String>,
    pub record_id: Option<i64>,
    pub state: Option<Value>,
}

pub(super) struct Call {
    task: String,
    earlier: PromptContext,
}

fn said(state: &Value, key: &str) -> String {
    state[key].as_str().unwrap_or_default().to_owned()
}

fn whole_task(recorded: &str, user_prompt: Option<&str>) -> Option<String> {
    if recorded.chars().count() < CUT_AT {
        return Some(recorded.to_owned());
    }
    let prompt = user_prompt?;
    [Some(prompt), without_wrapper(prompt, recorded)]
        .into_iter()
        .flatten()
        .map(typed_words)
        .find(|whole| both_ends(whole) == recorded || tail_chars(whole, CUT_AT) == recorded)
}

fn without_wrapper<'a>(prompt: &'a str, recorded: &str) -> Option<&'a str> {
    let (lead, message) = prompt.split_once('\n')?;
    let message = if lead.ends_with(WRAPPER_LEAD) {
        message
    } else {
        prompt
    };
    let end = message.rfind(recorded)? + recorded.len();
    message.get(..end)
}

impl Supply {
    fn has_situation(&self) -> bool {
        let project = last_part(&self.project_path);
        has_situation(&self.item_text, project, self.by_review)
    }

    fn call(&self) -> Result<Call, &'static str> {
        let state = self.state.as_ref().ok_or("no recorded call names it")?;
        let task = whole_task(&said(state, "task"), self.user_prompt.as_deref())
            .ok_or("its long prompt is not in its turn")?;
        Ok(Call {
            task,
            earlier: PromptContext {
                earlier_ask: said(state, "earlier_ask"),
                last_action: said(state, "last_assistant_action"),
            },
        })
    }

    fn candidate(&self) -> Candidate<'_> {
        Candidate {
            id: self.lesson_id,
            kind: &self.kind,
            text: &self.item_text,
            situational: true,
            topic_line: false,
        }
    }

    fn request(&self, call: &Call, model: &str) -> DecisionRequest {
        let lesson = [self.candidate()];
        DecisionRequest {
            model: model.to_owned(),
            state: state(&call.task, &call.earlier, &lesson),
            questions: questions(&lesson),
        }
    }

    fn given(&self, reply: Reply) -> (Given, Value) {
        let answers = match reply {
            Reply::Answered { answers, .. } => answers,
            Reply::Failed(error) => return (Given::Failed, json!(error)),
        };
        let supply = compose(&Asked::answered(answers), &[self.candidate()]);
        let given = match &supply {
            Some(supply) if !supply.no_answer.is_empty() => Given::Failed,
            Some(supply) if supply.keep.is_empty() => Given::LeftOut,
            Some(_) => Given::Yes,
            None => Given::Failed,
        };
        (given, supply.map_or(Value::Null, |supply| supply.json()))
    }
}

pub(super) fn pairs(supplies: Vec<Supply>) -> Vec<(Verdict, Vec<Supply>)> {
    let mut by_pair: BTreeMap<(i64, i64), Vec<Supply>> = BTreeMap::new();
    for supply in supplies.into_iter().filter(Supply::has_situation) {
        by_pair
            .entry((supply.session_id, supply.lesson_id))
            .or_default()
            .push(supply);
    }
    by_pair
        .into_values()
        .map(|supplies| {
            let verdict = Verdict::of(supplies.iter().map(|supply| supply.verdict.as_str()));
            (verdict, supplies)
        })
        .collect()
}

struct Run<'a, J> {
    jev: &'a J,
    keeps: Keeps,
    lines: Vec<Value>,
    failures: usize,
    stopped: Option<String>,
}

impl<J: Jev> Run<'_, J> {
    async fn ask(&mut self, supply: &Supply) -> Given {
        let call = match supply.call() {
            Ok(call) => call,
            Err(why) => {
                self.line(supply, json!({ "not_asked": why }));
                return Given::NotAsked(why);
            }
        };
        if self.stopped.is_some() {
            return Given::Failed;
        }
        let request = supply.request(&call, self.jev.model());
        let reply = self
            .jev
            .ask(Source::Session(supply.session_id), &request)
            .await;
        let (given, composed) = supply.given(reply);
        self.failures = if given == Given::Failed {
            self.failures + 1
        } else {
            0
        };
        if self.failures >= FAILURES_IN_A_ROW {
            self.stopped = Some(format!("{FAILURES_IN_A_ROW} calls in a row failed"));
        }
        self.line(
            supply,
            json!({
                "request": self.keeps.request(&request),
                "composed": composed,
                "given": given == Given::Yes,
            }),
        );
        given
    }

    fn line(&mut self, supply: &Supply, more: Value) {
        let mut line = json!({
            "point": POINT,
            "question_set": QUESTION_SET,
            "item_id": supply.item_id,
            "session_id": supply.session_id,
            "lesson_id": supply.lesson_id,
            "supplied_at": supply.supplied_at,
            "verdict": supply.verdict,
            "record_id": supply.record_id,
        });
        if let (Some(line), Value::Object(more)) = (line.as_object_mut(), more) {
            line.extend(more);
        }
        self.lines.push(line);
    }
}

pub(super) async fn replay(
    supplies: Vec<Supply>,
    jev: &impl Jev,
    keeps: Keeps,
) -> (Report, Vec<Value>) {
    let mut run = Run {
        jev,
        keeps,
        lines: Vec::new(),
        failures: 0,
        stopped: None,
    };
    let mut pairs_seen = Vec::new();
    for (verdict, supplies) in pairs(supplies) {
        let mut given = Vec::new();
        for supply in &supplies {
            if verdict.is_decided_by(&supply.verdict) {
                given.push(run.ask(supply).await);
            }
        }
        pairs_seen.push(Pair { verdict, given });
    }
    let report = Report::of(&pairs_seen, run.stopped);
    (report, run.lines)
}

pub(super) async fn run(
    persist: &PersistHandle,
    jev: &impl Jev,
    since: Option<DateTime<Utc>>,
    out: &Output,
) -> Result<()> {
    let since = since.unwrap_or_else(|| Utc::now() - Duration::days(DAYS));
    let supplies: Vec<Supply> = sqlx::query_as(SUPPLIES)
        .bind(since)
        .fetch_all(persist.pool())
        .await?;
    let (report, lines) = replay(supplies, jev, out.keeps).await;
    out.write(&lines)?;
    println!("{POINT} ({QUESTION_SET}), lessons given for a prompt since {since}");
    println!("{report}");
    Ok(())
}
