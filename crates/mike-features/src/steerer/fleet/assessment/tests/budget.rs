use chrono::{Duration, Utc};
use serde_json::json;
use uuid::Uuid;

use super::super::conversation::{Binding, Kept, MAX_TOKENS, Started};
use super::super::fold::Opening;
use super::super::messages::{Messages, Scene};
use super::super::render::BLOCK_CHARS;
use super::super::{MAX_BYTES, Passed};
use super::*;
use crate::llm::claude::thread::Conversation;
use crate::steerer::anchor::Anchor;
use crate::steerer::checklist_point::questions::questions;
use crate::steerer::checklist_point::state::state;
use crate::steerer::checklist_point::{Evidence, Part, brief};
use crate::steerer::fleet::context::EvalInputs;
use crate::steerer::fleet::input_budget::VerifierInputBudget;
use crate::steerer::fleet::session_block::SESSION_BLOCK_CHARS;
use crate::steerer::fleet::verifier_judge::VerifierJudgeContext;

const JEV_CHARS: usize = 45_000;
const V1_CHARS: usize = 43_000;
const WIDE_CHARS: usize = 59_000;

fn long(n: usize, unit: &str) -> Criterion {
    let start = format!("Goal {n} starts here");
    let end = format!("and goal {n} ends here");
    Criterion {
        context: Some(format!("words {n} {}", unit.repeat(500))),
        ..goal(&format!("{start} {} {end}", unit.repeat(500)))
    }
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

fn inputs() -> EvalInputs {
    EvalInputs {
        eval_text: "r".repeat(20_000),
        operator_ask: "a".repeat(20_000),
        last_user_message: "l".repeat(20_000),
        tool_calls_summary: "tool call\n".repeat(2_000),
        anchor: Some(Anchor {
            state_of_play: "s".repeat(5_000),
            next: "n".repeat(5_000),
        }),
        trigger_point: "response",
        turn_origin: "primary".to_owned(),
        ..EvalInputs::default()
    }
}

struct Writer {
    budget: VerifierInputBudget,
    limit: usize,
    inputs: EvalInputs,
    session: String,
    binding: Binding,
    kept: Option<Kept>,
    started: usize,
}

impl Writer {
    fn new(budget: VerifierInputBudget, limit: usize) -> Self {
        Self {
            budget,
            limit,
            inputs: inputs(),
            session: "e".repeat(SESSION_BLOCK_CHARS),
            binding: Binding {
                machine: Uuid::from_u128(1),
                model: "claude/sonnet, effort low".to_owned(),
                prompt: "p".to_owned(),
                rubric: "v4".to_owned(),
            },
            kept: None,
            started: 0,
        }
    }

    fn messages(&self, a: &Assessment, digest: &str) -> Messages {
        let (asks, fires) = match self.budget {
            VerifierInputBudget::V1Wide => (10_000, 1_600),
            _ => (5_000, 800),
        };
        let context = VerifierJudgeContext {
            accumulated_ask: "k".repeat(asks),
            trajectory_digest: digest.to_owned(),
            prior_fires_digest: "f".repeat(fires),
            thread_criteria: Some("the list".to_owned()),
            budget: self.budget,
            assessment: Some(a.block()),
            ..VerifierJudgeContext::default()
        };
        Scene {
            inputs: &self.inputs,
            context: &context,
            session_block: &self.session,
            part: Part::Last,
        }
        .messages(a.version, "A newer ask.")
    }

    fn say(&mut self, a: &Assessment, digest: &str, wanted: &[String]) {
        let messages = self.messages(a, digest);
        assert!(
            chars(&messages.full) <= self.limit,
            "{:?}: {} characters",
            self.budget,
            chars(&messages.full)
        );
        let may = self
            .binding
            .may_continue(self.kept.as_ref(), &messages.continued, Utc::now());
        let (said, before) = match (may, &self.kept) {
            (Ok(()), Some(kept)) => (messages.continued, kept.last.tokens),
            (because, _) => {
                assert!(matches!(because, Err(Started::First | Started::TooLong)));
                self.started += 1;
                (messages.full, 0)
            }
        };
        for text in wanted {
            assert!(said.contains(text), "a question is missing: {text}");
        }
        let added = i64::try_from(chars(&said).div_ceil(3)).unwrap_or(i64::MAX);
        let tokens = before + added;
        assert!(before == 0 || tokens <= MAX_TOKENS, "{tokens} tokens");
        self.kept = Some(self.binding.kept(
            Conversation {
                id: "c".to_owned(),
                forked_from: None,
                machine: Some(Uuid::from_u128(1)),
                answered_at: Utc::now() - Duration::minutes(1),
                cached_secs: 3_600,
                tokens: tokens + 300,
            },
            a.version,
            None,
        ));
    }
}

fn jev_request(asked: &[Criterion], digest: &str) -> String {
    let earlier = ["p".repeat(300), "q".repeat(300)];
    let turn_end = "t".repeat(5_000);
    let evidence = Evidence {
        part: Part::Last,
        trajectory: digest,
        turn_end: &turn_end,
        earlier_turns: &earlier,
    };
    json!({
        "model": "typesafe/jev-1.14",
        "state": state(asked, &evidence),
        "questions": questions(asked, Part::Last),
    })
    .to_string()
}

#[test]
fn forty_turns_stay_within_the_budget_and_keep_open_questions() {
    let criteria: Vec<Criterion> = (1..=15).map(|n| long(n, "w ")).collect();
    let wanted: Vec<String> = criteria.iter().map(|c| brief(&c.text)).collect();
    let keys: Vec<String> = {
        let mut a = Assessment::default();
        a.open(&criteria, &opening(1, "v4"));
        a.items.iter().map(|i| i.key.clone()).collect()
    };
    assert!(wanted[0].contains("Goal 1 starts here") && wanted[0].contains("goal 1 ends here"));
    let digest = "1. [req 1234567] Bash (execute) `cargo test` → ok\n".repeat(200);
    let digest = &digest[..8_000 - 8_000 % 52];
    let mut a = Assessment::default();
    let mut writers = [
        Writer::new(VerifierInputBudget::V1, V1_CHARS),
        Writer::new(VerifierInputBudget::V1Wide, WIDE_CHARS),
    ];
    for turn in 1..=40 {
        a.open(
            &criteria,
            &Opening {
                newest_ask: Some(turn),
                ..opening(1_230_000 + turn, "v4")
            },
        );
        let asked = a.to_ask(&criteria);
        assert_eq!(asked.len(), 15, "turn {turn}");
        let request = jev_request(&asked, digest);
        assert!(
            chars(&request) <= JEV_CHARS,
            "{} characters",
            chars(&request)
        );
        for text in &wanted {
            assert!(request.contains(text.as_str()), "turn {turn}: {text}");
        }
        a.reply(
            &asked,
            &[(Status::Missing, 0.9); 15],
            &seen(1_230_000 + turn, false),
        );
        a.later = (0..100)
            .map(|n| Passed {
                call: 8_000_000 + n,
                at: 12_300_000 + turn,
            })
            .collect();
        a.fit();
        a.version += 1;
        let saved = serde_json::to_vec(&a).map_or(usize::MAX, |body| body.len());
        assert!(saved <= MAX_BYTES, "{saved} bytes");
        let found: Vec<String> = a.items.iter().map(|i| i.key.clone()).collect();
        assert_eq!(found, keys);
        assert!(chars(&a.block()) <= BLOCK_CHARS, "{}", chars(&a.block()));
        for writer in &mut writers {
            writer.say(&a, digest, &wanted);
        }
    }
    for writer in &writers {
        assert!(writer.started >= 3, "{} starts", writer.started);
    }
}

#[test]
fn fifteen_items_in_four_byte_characters_fit_when_the_words_go() {
    let mut criteria: Vec<Criterion> = (1..=15).map(|n| long(n, "\u{1f980}")).collect();
    let mut a = Assessment::default();
    a.visit(&criteria, &opening(1, "v4"), &[(Status::Missing, 0.9); 15]);
    a.later = (0..100)
        .map(|n| Passed {
            call: 8_000_000 + n,
            at: 12_300_000,
        })
        .collect();
    a.fit();
    let bytes = serde_json::to_vec(&a).map_or(usize::MAX, |body| body.len());
    assert!(bytes <= MAX_BYTES, "{bytes} bytes");
    for item in &a.items {
        assert!(chars(&item.text) > 390);
    }
    for criterion in &mut criteria {
        criterion.context = None;
    }
    assert!(a.items.iter().any(|item| item.words.is_none()));
}
