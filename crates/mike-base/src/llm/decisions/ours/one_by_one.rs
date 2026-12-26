use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::fit;
use super::local::{LocalModel, Read, too_long};
use super::parts::Parts;
use super::prompt::{self, Asks};
use super::routes::{Corrections, Lane};
use super::together::{self, Together};
use crate::llm::LlmError;
use crate::llm::decisions::{Answer, DecisionRequest, Question, schema_error};

const CHAT: &str = "/v1/chat/completions";
const LEAST_FOR_THE_FACTS: usize = 1_500;
const NEITHER: [&str; 3] = ["none", "new", "unknown"];

impl LocalModel {
    pub(super) async fn one_by_one(
        &self,
        point: &str,
        request: &DecisionRequest,
        lane: Lane,
        parts: &Parts,
    ) -> Result<BTreeMap<String, Read>, LlmError> {
        if let Some(together) =
            Together::of(point, request).filter(|asked| asked.measured_in(&self.corrections))
        {
            match self.all_at_once(&together, lane, parts).await {
                Err(LlmError::Schema(why)) => {
                    tracing::warn!(%why, point, "decisions: the questions are asked one by one");
                }
                done => return done,
            }
        }
        let limits = fit::tries(point, fit::chat_chars(point));
        for (at, chars) in limits.iter().enumerate() {
            match self
                .questions_within((point, *chars), request, lane, parts)
                .await
            {
                Err(error) if too_long(&error) && at + 1 < limits.len() => {}
                done => return done,
            }
        }
        Err(fit::does_not_fit())
    }

    async fn all_at_once(
        &self,
        together: &Together,
        lane: Lane,
        parts: &Parts,
    ) -> Result<BTreeMap<String, Read>, LlmError> {
        let reply = self
            .post(CHAT, &together.request(&self.served_as, lane.slot()), parts)
            .await?;
        let mut tokens = tokens_read(&reply);
        let read = together.read(&reply)?;
        Ok(read
            .into_iter()
            .map(|(key, yes)| {
                let answer = Answer::Noul {
                    noul: self
                        .corrections
                        .yes(together::POINT, &together::measured_as(&key), yes),
                    confidence: None,
                };
                let raw = json!({ "yes": yes });
                let tokens = std::mem::take(&mut tokens);
                (
                    key,
                    Read {
                        answer,
                        raw,
                        tokens,
                    },
                )
            })
            .collect())
    }

    async fn questions_within(
        &self,
        (point, chars): (&str, usize),
        request: &DecisionRequest,
        lane: Lane,
        parts: &Parts,
    ) -> Result<BTreeMap<String, Read>, LlmError> {
        let asked: Vec<(&String, Vec<Question>)> = request
            .questions
            .iter()
            .map(|(key, question)| (key, in_rounds(question)))
            .collect();
        let mut beside = 0;
        for round in asked.iter().flat_map(|(_, rounds)| rounds) {
            beside = beside.max(prompt::user("", round)?.0.chars().count());
        }
        let room = chars.saturating_sub(beside).max(LEAST_FOR_THE_FACTS);
        fit::refuse_to_cut(point, &request.state, room)?;
        let state = fit::within(&request.state, room, prompt::stored_text);
        let mut read = BTreeMap::new();
        for (key, rounds) in asked {
            let answer = self
                .one_question((point, key), &state, rounds, (lane, parts))
                .await?;
            read.insert(key.clone(), answer);
        }
        Ok(read)
    }

    async fn one_question(
        &self,
        named: (&str, &str),
        state: &str,
        mut rounds: Vec<Question>,
        by: (Lane, &Parts),
    ) -> Result<Read, LlmError> {
        if rounds.len() > 1 {
            let mut winners = BTreeMap::new();
            let mut asks = String::new();
            for round in rounds {
                let won = self.put(named, state, &round, by).await?;
                if let (
                    Question::Choice {
                        instructions,
                        criteria,
                    },
                    Answer::Choice { choice, .. },
                ) = (round, won.answer)
                {
                    winners.extend(
                        criteria
                            .iter()
                            .filter(|(key, _)| NEITHER.contains(&key.as_str()))
                            .map(|(k, v)| (k.clone(), v.clone())),
                    );
                    winners.extend(
                        criteria
                            .get_key_value(&choice)
                            .map(|(k, v)| (k.clone(), v.clone())),
                    );
                    asks = instructions;
                }
            }
            rounds = vec![Question::Choice {
                instructions: asks,
                criteria: winners,
            }];
        }
        match rounds.pop() {
            Some(last) => self.put(named, state, &last, by).await,
            None => Err(schema_error("a question without a round".to_owned())),
        }
    }

    async fn put(
        &self,
        named: (&str, &str),
        state: &str,
        question: &Question,
        (lane, parts): (Lane, &Parts),
    ) -> Result<Read, LlmError> {
        let (user, asks) = prompt::user(state, question)?;
        let reply = self
            .post(
                CHAT,
                &prompt::request(&self.served_as, lane.slot(), &user),
                parts,
            )
            .await?;
        read_reply(&self.corrections, named, asks, &reply)
    }
}

fn in_rounds(question: &Question) -> Vec<Question> {
    match question {
        Question::Choice {
            instructions,
            criteria,
        } if criteria.len() > prompt::MOST_OPTIONS => {
            let (neither, options): (Vec<_>, Vec<_>) = criteria
                .iter()
                .partition(|(key, _)| NEITHER.contains(&key.as_str()));
            options
                .chunks(prompt::MOST_OPTIONS - neither.len())
                .map(|part| Question::Choice {
                    instructions: instructions.clone(),
                    criteria: part
                        .iter()
                        .chain(&neither)
                        .map(|(k, v)| ((*k).clone(), (*v).clone()))
                        .collect(),
                })
                .collect()
        }
        other => vec![other.clone()],
    }
}

fn tokens_read(reply: &Value) -> i32 {
    reply["usage"]["prompt_tokens"]
        .as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or(0)
}

fn letters(of: usize) -> impl Fn(&str) -> Option<usize> {
    move |text| {
        (0..of).find(|at| {
            prompt::letter(*at)
                .is_some_and(|letter| text.len() == letter.len_utf8() && text.starts_with(letter))
        })
    }
}

fn read_reply(
    corrections: &Corrections,
    (point, key): (&str, &str),
    asks: Asks,
    reply: &Value,
) -> Result<Read, LlmError> {
    let nothing = || schema_error(format!("no answer to `{key}` among the likely tokens"));
    let tokens = tokens_read(reply);
    let first = &reply["choices"][0]["logprobs"]["content"][0];
    let (answer, raw) = match asks {
        Asks::YesOrNo => {
            let yes = prompt::shares(first, prompt::yes_no, 2).ok_or_else(nothing)?[0];
            let answer = Answer::Noul {
                noul: corrections.yes(point, key, yes),
                confidence: None,
            };
            (answer, json!({ "yes": yes }))
        }
        Asks::OneOf(options) => {
            let found =
                prompt::shares(first, letters(options.len()), options.len()).ok_or_else(nothing)?;
            let read: BTreeMap<String, f64> = options.into_iter().zip(found).collect();
            let raw = json!(read);
            let probabilities = corrections.choice(point, key, read);
            let choice = probabilities
                .iter()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map(|(option, _)| option.clone())
                .ok_or_else(nothing)?;
            let answer = Answer::Choice {
                choice,
                probabilities,
                confidence: None,
            };
            (answer, raw)
        }
        Asks::Level(levels) => {
            let found = prompt::shares(first, letters(levels), levels).ok_or_else(nothing)?;
            let score = found.iter().enumerate().map(|(at, p)| at as f64 * p).sum();
            let probabilities: BTreeMap<String, f64> = found
                .iter()
                .enumerate()
                .map(|(at, p)| (at.to_string(), *p))
                .collect();
            let raw = json!(probabilities);
            let answer = Answer::Score {
                score,
                probabilities,
                confidence: None,
            };
            (answer, raw)
        }
    };
    Ok(Read {
        answer,
        raw,
        tokens,
    })
}
