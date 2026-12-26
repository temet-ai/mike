use serde_json::Value;

use super::{facts, read};
use crate::analysis::judge::cues::Fact;
use crate::dossier::turn_receipts::EXTRACTOR;
use crate::llm::decisions::learning::replay::{Rebuilder, Rebuilding};
use crate::store::persistence::{PersistError, PersistHandle};

pub fn source_key(turn: i64, fact: Fact) -> String {
    format!("turn:{turn}/{}", fact.question())
}

fn read_key(source_key: &str) -> Option<(i64, Fact)> {
    let (turn, question) = source_key.strip_prefix("turn:")?.split_once('/')?;
    let fact = Fact::ALL
        .into_iter()
        .find(|fact| fact.question() == question)?;
    Some((turn.parse().ok()?, fact))
}

async fn asked_of(
    persist: &PersistHandle,
    source_key: &str,
) -> Result<Option<Value>, PersistError> {
    let Some((turn, fact)) = read_key(source_key) else {
        return Ok(None);
    };
    let found = read(persist, vec![(turn, String::new())]).await?;
    Ok(found.first().map(|turn| facts::asked(turn, fact)))
}

fn rebuilt<'a>(persist: &'a PersistHandle, source_key: &'a str) -> Rebuilding<'a> {
    Box::pin(asked_of(persist, source_key))
}

pub fn rebuilders() -> Vec<Rebuilder> {
    vec![Rebuilder {
        source: EXTRACTOR,
        source_version: facts::SOURCE_VERSION,
        rebuild: rebuilt,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_key_names_the_turn_and_the_question() {
        for fact in Fact::ALL {
            let read = read_key(&source_key(55, fact)).map(|(turn, fact)| (turn, fact.question()));
            assert_eq!(read, Some((55, fact.question())));
        }
        for other in [
            "turn:55",
            "turn:55/delivery",
            "turn:x/check_happened",
            "request:5",
        ] {
            assert!(read_key(other).is_none(), "{other}");
        }
    }
}
