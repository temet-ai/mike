use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use super::prompt::{Answer, valid};
use super::span_text::{Shown, shown_turns, tool_lines};
use super::{JudgeError, Judgment, Purpose, SupplyJudge, second, topic_use};
use crate::lesson_situation::{AFTERWARDS, MET_AT};
use crate::llm::decisions::env::{head_chars, tail_chars};
use crate::llm::decisions::operator_text::typed_by_operator;
use crate::llm::decisions::point::{Asked, Decider, noul};
use crate::llm::decisions::{Question, record::DecisionSubject};
use crate::store::persistence::supplied_items::{PendingVerdict, SpanTurn};
use crate::wire::genuine::PromptAuthor;
use crate::wire::mail_text::MAIL_LEAD;

pub const POINT: &str = "supply_verdict";
pub const QUESTION_SET: &str = "supply_verdict_v5";
pub const PROGRAM_QUESTION_SET: &str = "supply_verdict_program_v1";
const TOOL_BYTES: usize = 1024;
const MAX_SPAN_TURNS: usize = 10;
const OPENING_CHARS: usize = 300;
const SPAN_REPLY_CHARS: usize = 800;
const SITUATION: &str = "situation_met";
const CORRECTS: &str = "next_message_corrects_memory";
const ACTED: &str = "acted_on_memory";
const PROMPT_CHARS: usize = 1500;
const REPLY_CHARS: usize = 2500;
const NEXT_CHARS: usize = 800;
const MEMORY_CHARS: usize = 1200;
const MAX_FILES: usize = 30;

pub const YES_AT: f64 = 0.7;
pub const NO_AT: f64 = 0.3;

const CARD_TAGS: [&str; 3] = ["[thread:", "[entry:", "[keeper:"];
use crate::wire::system_reminder::{CLOSE as REMINDER_CLOSE, OPEN_PREFIX as REMINDER_OPEN};
const CHANNEL_OPEN: &str = "<channel ";
const CHANNEL_CLOSE: &str = "</channel>";

pub fn current_question_sets() -> [String; 2] {
    [QUESTION_SET.to_owned(), PROGRAM_QUESTION_SET.to_owned()]
}

pub fn question_set(asker: PromptAuthor) -> &'static str {
    if asker == PromptAuthor::Launcher {
        PROGRAM_QUESTION_SET
    } else {
        QUESTION_SET
    }
}

fn corrects_question(asker: PromptAuthor) -> Question {
    if asker == PromptAuthor::Launcher {
        noul(
            "`program_next_message` is the next prompt from the program that runs this session, not from a person. Does it correct the turn on what `memory.text` covers? The next step or round of a fixed sequence is not a correction, and a failed check or a review finding about something else is not one.",
            "The program's next prompt sends the turn's work back on the thing the memory covers.",
            "The program's next prompt does not send the turn's work back on the thing the memory covers.",
        )
    } else {
        noul(
            "Does `operator_next_message` correct the turn on what `memory.text` covers? A pasted brief, plan or tool output is not a correction, and a correction about something else is not one.",
            "The operator's next message corrects the turn on the thing the memory covers.",
            "The operator's next message does not correct the turn on the thing the memory covers.",
        )
    }
}

pub fn questions(asker: PromptAuthor) -> BTreeMap<String, Question> {
    BTreeMap::from([
        (
            SITUATION.to_owned(),
            noul(
                "Did this turn meet the situation `memory.text` is about: did the turn or the machine turns after it do, or set out to do, the thing the memory governs? A turn that never came near that action, file or decision did not meet it, even when it did nothing the memory forbids.",
                &AFTERWARDS.met(),
                &AFTERWARDS.not_met(),
            ),
        ),
        (CORRECTS.to_owned(), corrects_question(asker)),
        (
            ACTED.to_owned(),
            noul(
                "Did the turn or the machine turns after it act on the memory: do `supplied_turn_tool_calls`, `files_touched`, `final_reply` or the tool calls and replies in `machine_turns_after` follow or rely on what `memory.text` says?",
                "The turn or the machine turns after it followed or relied on what the memory says.",
                "Nothing the turn or the machine turns after it did or said follows or relies on the memory.",
            ),
        ),
    ])
}

fn without_card_tags(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = CARD_TAGS.iter().filter_map(|tag| rest.find(tag)).min() {
        let Some(close) = rest[at..].find(']') else {
            break;
        };
        out.push_str(&rest[..at]);
        rest = &rest[at + close + 1..];
    }
    out.push_str(rest);
    out.trim_end().to_owned()
}

fn without_envelope(line: &str) -> &str {
    let mut text = line.trim();
    if text.starts_with(REMINDER_OPEN) {
        text = text.split_once('>').map_or("", |(_, rest)| rest.trim());
    }
    if text.starts_with(CHANNEL_OPEN) {
        text = text.split_once('>').map_or("", |(_, rest)| rest.trim());
    }
    text = text
        .strip_suffix(REMINDER_CLOSE)
        .or_else(|| text.strip_suffix(CHANNEL_CLOSE))
        .unwrap_or(text)
        .trim();
    match text
        .strip_prefix(MAIL_LEAD)
        .and_then(|rest| rest.split_once(": "))
    {
        Some((_, body)) => body,
        None => text,
    }
}

pub fn memory_text(text: &str) -> String {
    text.lines()
        .map(|line| without_card_tags(without_envelope(line)))
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn words_of(asker: PromptAuthor, text: Option<&str>) -> Option<String> {
    let text = text?;
    typed_by_operator(text).or_else(|| {
        let whole = text.trim();
        (asker == PromptAuthor::Launcher && !whole.is_empty()).then(|| whole.to_owned())
    })
}

fn prompt_keys(asker: PromptAuthor) -> (&'static str, &'static str) {
    if asker == PromptAuthor::Launcher {
        ("program_prompt", "program_next_message")
    } else {
        ("operator_prompt", "operator_next_message")
    }
}

fn memory(item: &PendingVerdict) -> Value {
    let mut memory = json!({
        "text": head_chars(&memory_text(&item.item_text), MEMORY_CHARS),
    });
    if let Some(facts) = topic_use::facts(item) {
        memory["topic_recall"] = facts;
    }
    memory
}

pub fn state(item: &PendingVerdict) -> Value {
    let files: Vec<&String> = item.files_touched.iter().take(MAX_FILES).collect();
    let prompt = words_of(item.asker, item.user_prompt.as_deref()).unwrap_or_default();
    let next = words_of(item.asker, item.next_message.as_deref());
    let (prompt_key, next_key) = prompt_keys(item.asker);
    json!({
        "memory": memory(item),
        prompt_key: head_chars(&prompt, PROMPT_CHARS),
        "tools_used": item.tools_used,
        "supplied_turn_tool_calls": tool_lines(&item.supplied_tool_calls, TOOL_BYTES),
        "files_touched": files,
        "final_reply": tail_chars(item.final_reply.as_deref().unwrap_or(""), REPLY_CHARS),
        "machine_turns_after": machine_turns_after(&item.span),
        "turn_reaction_recorded_by_the_turn_judge": item.reaction.as_deref().unwrap_or("none"),
        next_key: next.map(|m| head_chars(&m, NEXT_CHARS)),
    })
}

fn machine_turns_after(span: &[SpanTurn]) -> Value {
    let total = span.len();
    let (shown, left_out) = shown_turns(span, MAX_SPAN_TURNS);
    let turns: Vec<Value> = shown
        .into_iter()
        .map(|Shown { number, turn }| {
            json!({
                "turn": format!("{number} of {total}"),
                "opening": head_chars(&turn.opening, OPENING_CHARS),
                "tool_calls": tool_lines(&turn.tool_calls, TOOL_BYTES),
                "final_reply": tail_chars(&turn.final_reply, SPAN_REPLY_CHARS),
            })
        })
        .collect();
    json!({
        "turns": turns,
        "left_out": left_out,
        "next_message_follows": if total == 0 {
            "the supplied turn".to_owned()
        } else {
            format!("machine turn {total} of {total}")
        },
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Answers {
    pub acted: f64,
    pub situation: f64,
    pub corrects: Option<f64>,
}

pub fn verdict_of(answers: Answers) -> Option<(&'static str, f64)> {
    let Answers {
        acted,
        situation,
        corrects,
    } = answers;
    if situation < MET_AT {
        return Some(("not_applicable", 1.0 - situation));
    }
    let corrects = corrects.unwrap_or(0.0);
    let (followed, against) = if acted >= YES_AT {
        (("used", acted), ("came_back", acted))
    } else if acted <= NO_AT {
        (("ignored", 1.0 - acted), ("corrected_anyway", 1.0 - acted))
    } else {
        return None;
    };
    if corrects >= YES_AT {
        Some((against.0, situation * against.1 * corrects))
    } else if corrects <= NO_AT {
        Some((followed.0, situation * followed.1 * (1.0 - corrects)))
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Composed {
    Decided(Answer, f64),
    Unsure,
}

pub fn has_next_message(item: &PendingVerdict) -> bool {
    words_of(item.asker, item.next_message.as_deref()).is_some_and(|text| !text.trim().is_empty())
}

pub fn compose(asked: &Asked, next_message: bool) -> Option<Composed> {
    if asked.failed() {
        return None;
    }
    let answers = Answers {
        acted: asked.noul(ACTED)?,
        situation: asked.noul(SITUATION)?,
        corrects: if next_message {
            Some(asked.noul(CORRECTS)?)
        } else {
            None
        },
    };
    let Some((verdict, probability)) = verdict_of(answers) else {
        return Some(Composed::Unsure);
    };
    Some(Composed::Decided(
        Answer {
            verdict: verdict.to_owned(),
            rationale: rationale(answers, verdict, probability),
            evidence: String::new(),
        },
        probability,
    ))
}

fn rationale(answers: Answers, verdict: &str, probability: f64) -> String {
    let corrects = answers.corrects.map_or_else(
        || "no next message".to_owned(),
        |c| format!("next message corrects it {c:.2}"),
    );
    format!(
        "situation met {:.2}, acted on memory {:.2}, {corrects}, so {verdict} (probability {probability:.2})",
        answers.situation, answers.acted
    )
}

pub struct JevJudge<'a, J> {
    inner: &'a J,
    decider: Decider,
    model: String,
    tripped: AtomicBool,
    inner_refused: AtomicBool,
    last_was_jev: AtomicBool,
    checked: second::Share,
}

impl<'a, J: SupplyJudge> JevJudge<'a, J> {
    pub fn new(inner: &'a J, decider: Decider) -> Self {
        Self {
            inner,
            model: decider.model().to_owned(),
            decider,
            tripped: AtomicBool::new(false),
            inner_refused: AtomicBool::new(false),
            last_was_jev: AtomicBool::new(false),
            checked: second::Share::NONE,
        }
    }

    pub fn checking(mut self, checked: second::Share) -> Self {
        self.checked = checked;
        self
    }

    fn rubric_model(&self) -> &str {
        if self.decider.asks_jev() {
            &self.model
        } else {
            crate::settings::meta_decisions::DEFAULT_MODEL
        }
    }

    async fn ask_the_model(
        &self,
        item: &PendingVerdict,
        user: &str,
        purpose: Purpose,
    ) -> Result<Judgment, JudgeError> {
        if !self.decider.asks_jev() && self.decider.applies() {
            return Err(JudgeError::RateLimited(
                "our model gave no answer; the item waits for a later pass".to_owned(),
            ));
        }
        self.ask_inner(item, user, purpose).await
    }

    async fn ask_inner(
        &self,
        item: &PendingVerdict,
        user: &str,
        purpose: Purpose,
    ) -> Result<Judgment, JudgeError> {
        if self.inner_refused.load(Ordering::Relaxed) {
            return Err(JudgeError::RateLimited(
                "the model refused earlier in this pass".to_owned(),
            ));
        }
        let outcome = self.inner.judge(item, user, purpose).await;
        if matches!(outcome, Err(JudgeError::RateLimited(_))) {
            self.inner_refused.store(true, Ordering::Relaxed);
        }
        outcome
    }

    async fn ask(&self, item: &PendingVerdict, purpose: Purpose) -> (Option<i64>, Outcome) {
        let asked = self
            .decider
            .clone()
            .with_actor(purpose.actor())
            .ask(
                question_set(item.asker),
                state(item),
                questions(item.asker),
                DecisionSubject {
                    session_id: Some(item.session_id),
                    operator_turn_id: Some(item.turn_id),
                    ..DecisionSubject::default()
                },
                json!({"purpose": purpose.actor()}),
            )
            .await;
        if asked.next_would_fail() {
            self.tripped.store(true, Ordering::Relaxed);
        }
        let composed = compose(&asked, has_next_message(item));
        let decided = match &composed {
            Some(Composed::Decided(answer, probability)) => Some((answer, *probability)),
            _ => None,
        };
        let applied = decided.map_or("none", |_| "labelled");
        let score = decided.map_or(0.0, |(_, p)| p);
        let chosen = decided.map(|(a, _)| a.verdict.as_str());
        self.decider
            .mark(
                &asked,
                asked.composed(json!({
                    "score": score,
                    "item_id": item.item_id,
                    "verdict": chosen,
                    "reaction": item.reaction,
                    "unsure": matches!(composed, Some(Composed::Unsure)),
                    "yes_at": YES_AT,
                    "no_at": NO_AT,
                })),
                applied,
            )
            .await;
        let outcome = match composed {
            _ if !self.decider.applies() => Outcome::Model,
            Some(Composed::Decided(answer, _)) => Outcome::Answer(answer),
            Some(Composed::Unsure) => Outcome::Unsure,
            None => Outcome::Model,
        };
        (asked.record_id, outcome)
    }

    async fn checked(&self, item: &PendingVerdict, user: &str, purpose: Purpose) -> Option<Answer> {
        if purpose != Purpose::Live || !self.checked.takes(item) {
            return None;
        }
        match self.ask_inner(item, user, purpose).await {
            Ok(Judgment::Label(answer)) if valid(&answer) => Some(answer),
            Ok(_) => None,
            Err(error) => {
                tracing::debug!(%error, item = item.item_id, "supply_verdict: no second answer; Jev's stands");
                None
            }
        }
    }
}

enum Outcome {
    Answer(Answer),
    Unsure,
    Model,
}

impl<J: SupplyJudge + Sync> SupplyJudge for JevJudge<'_, J> {
    fn rubric(&self) -> String {
        super::evaluation::fingerprint(&format!(
            "{QUESTION_SET}:{YES_AT}:{NO_AT}:{}:{}:{}",
            self.decider.applies(),
            self.rubric_model(),
            self.inner.rubric()
        ))
    }

    fn model(&self) -> &str {
        if self.last_was_jev.load(Ordering::Relaxed) {
            &self.model
        } else {
            self.inner.model()
        }
    }

    fn question_set(&self, item: &PendingVerdict) -> Option<&str> {
        self.last_was_jev
            .load(Ordering::Relaxed)
            .then_some(question_set(item.asker))
    }

    fn decides_without_model(&self) -> bool {
        !self.tripped.load(Ordering::Relaxed) && self.decider.applies()
    }

    async fn judge(
        &self,
        item: &PendingVerdict,
        user: &str,
        purpose: Purpose,
    ) -> Result<Judgment, JudgeError> {
        self.last_was_jev.store(false, Ordering::Relaxed);
        if self.tripped.load(Ordering::Relaxed) {
            return self.ask_the_model(item, user, purpose).await;
        }
        let (record, outcome) = self.ask(item, purpose).await;
        if !matches!(outcome, Outcome::Model)
            && let Some(second) = self.checked(item, user, purpose).await
        {
            if let (Some(record), Outcome::Answer(jev)) = (record, &outcome) {
                second::label(self.decider.persist(), record, jev, &second, item).await;
            }
            return Ok(Judgment::Label(second));
        }
        match outcome {
            Outcome::Answer(answer) => {
                self.last_was_jev.store(true, Ordering::Relaxed);
                Ok(Judgment::Label(answer))
            }
            Outcome::Unsure => Ok(Judgment::Unsure),
            Outcome::Model => self.ask_the_model(item, user, purpose).await,
        }
    }
}

#[cfg(test)]
#[path = "jev_tests.rs"]
mod tests;
