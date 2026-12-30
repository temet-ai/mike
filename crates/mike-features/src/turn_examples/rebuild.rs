use serde_json::Value;

use super::{Turn, facts, links, natural, outcomes, read};
use crate::analysis::judge::cues::Fact;
use crate::dossier::turn_receipts::EXTRACTOR;
use crate::llm::decisions::learning::hydrate::{Rebuilder, Rebuilding};
use crate::llm::decisions::learning::observations;
use crate::store::persistence::{PersistError, PersistHandle};

pub fn key_of(turn: i64, question: &str) -> String {
    format!("turn:{turn}/{question}")
}

fn read_key(source_key: &str) -> Option<(i64, &str)> {
    let (turn, question) = source_key.strip_prefix("turn:")?.split_once('/')?;
    Some((turn.parse().ok()?, question))
}

async fn asked_again(
    persist: &PersistHandle,
    source_key: &str,
    asked: fn(&Turn, &str) -> Option<Value>,
) -> Result<Option<Value>, PersistError> {
    let Some((turn, question)) = read_key(source_key) else {
        return Ok(None);
    };
    let found = read(persist, vec![(turn, String::new())]).await?;
    Ok(found.first().and_then(|turn| asked(turn, question)))
}

fn without_receipts(turn: &Turn, question: &str) -> Option<Value> {
    let fact = Fact::ALL
        .into_iter()
        .find(|fact| fact.question() == question)?;
    Some(facts::asked(turn, fact))
}

fn a_settled_fact<'a>(persist: &'a PersistHandle, source_key: &'a str) -> Rebuilding<'a> {
    Box::pin(asked_again(persist, source_key, without_receipts))
}

fn as_asked_live<'a>(persist: &'a PersistHandle, source_key: &'a str) -> Rebuilding<'a> {
    Box::pin(asked_again(persist, source_key, natural::asked))
}

fn a_message<'a>(persist: &'a PersistHandle, source_key: &'a str) -> Rebuilding<'a> {
    Box::pin(links::asked_again(persist, source_key))
}

fn a_noted_message<'a>(persist: &'a PersistHandle, source_key: &'a str) -> Rebuilding<'a> {
    Box::pin(links::asked_of_item(persist, source_key))
}

pub fn rebuilders() -> Vec<Rebuilder> {
    let live = [
        outcomes::DIRECT,
        outcomes::READ,
        natural::ASKED_ACT,
        natural::CLAIM_WORDS,
        natural::REPLY_WORDS,
    ];
    let live = live.map(|source| Rebuilder {
        source,
        source_version: natural::SOURCE_VERSION,
        rebuild: as_asked_live,
    });
    let settled = Rebuilder {
        source: EXTRACTOR,
        source_version: facts::SOURCE_VERSION,
        rebuild: a_settled_fact,
    };
    let pointed = Rebuilder {
        source: links::SOURCE,
        source_version: natural::SOURCE_VERSION,
        rebuild: a_message,
    };
    let noted = Rebuilder {
        source: observations::SOURCE,
        source_version: observations::SOURCE_VERSION,
        rebuild: a_noted_message,
    };
    [settled, pointed, noted].into_iter().chain(live).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_key_names_the_turn_and_the_question() {
        for fact in Fact::ALL {
            let key = key_of(55, fact.question());
            assert_eq!(read_key(&key), Some((55, fact.question())));
        }
        for other in ["turn:55", "turn:x/check_happened", "request:5"] {
            assert!(read_key(other).is_none(), "{other}");
        }
    }

    #[test]
    fn every_source_of_a_turn_can_be_asked_again() {
        let known: Vec<&str> = rebuilders().iter().map(|one| one.source).collect();
        for (_, source) in natural::SOURCES {
            assert!(known.contains(&source), "{source}");
        }
        assert!(known.contains(&EXTRACTOR));
    }
}
