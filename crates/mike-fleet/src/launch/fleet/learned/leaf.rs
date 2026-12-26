use std::collections::BTreeMap;

use serde_json::Value;

use super::features::{Features, all_text, items, share_named, text};
use crate::launch::fleet::hunks::words;
use crate::launch::fleet::leaves::clauses::clauses;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asks {
    Met,
    RunsCheck,
    Caveat,
    Clause(usize),
}

fn parsed(key: &str) -> Option<(usize, Asks)> {
    let kinds = [
        ("criterion_", Asks::Met),
        ("runs_check_", Asks::RunsCheck),
        ("caveat_", Asks::Caveat),
    ];
    for (prefix, asks) in kinds {
        if let Some(place) = key.strip_prefix(prefix) {
            return Some((place.parse().ok()?, asks));
        }
    }
    let (place, clause) = key.strip_prefix("clause_")?.split_once('_')?;
    Some((place.parse().ok()?, Asks::Clause(clause.parse().ok()?)))
}

fn standing(state: &Value, criterion: &str) -> Option<String> {
    state
        .get("revision_proofs")?
        .as_array()?
        .iter()
        .find(|proof| text(proof, "criterion") == criterion)
        .map(|proof| text(proof, "standing").to_owned())
}

fn evidence(of: &str, state: &Value, report: &Value) -> Features {
    let of = words(of);
    let said = report.get("check_tests").map(all_text).unwrap_or_default();
    let cited = report
        .get("cited_receipts")
        .map(all_text)
        .unwrap_or_default();
    Features::default()
        .number("words_in_diff", share_named(&of, text(state, "diff")))
        .number(
            "words_in_output",
            share_named(&of, text(report, "exercised_output")),
        )
        .number("words_in_tests", share_named(&of, &said))
        .number("words_in_receipts", share_named(&of, &cited))
        .count("words", of.len())
}

pub fn features(state: &Value, key: &str) -> Option<Features> {
    let (place, asks) = parsed(key)?;
    let criterion = state.get("criteria")?.get(place.checked_sub(1)?)?;
    let report = state.get("report")?;
    let (asked, check) = (text(criterion, "text"), text(criterion, "check"));
    let about = match asks {
        Asks::Clause(at) => clauses(asked).get(at)?.clone(),
        Asks::RunsCheck => check.to_owned(),
        Asks::Met | Asks::Caveat => asked.to_owned(),
    };
    let caveats = report
        .get("unestablished")
        .map(all_text)
        .unwrap_or_default();
    let command = text(report, "exercised_command");
    let standing = standing(state, text(criterion, "id"));
    Some(
        evidence(&about, state, report)
            .known(
                "exercise_is_green",
                report
                    .get("exercised_exit")
                    .and_then(Value::as_i64)
                    .map(|exit| exit == 0),
            )
            .number("check_in_command", share_named(&words(check), command))
            .number("words_in_caveats", share_named(&words(&about), &caveats))
            .count("caveats", items(report, "unestablished"))
            .count("tests_changed", items(report, "tests_changed"))
            .count("obligations", items(state, "open_obligations"))
            .count("shared", items(state, "shared_with"))
            .count("files_not_shown", items(state, "files_not_shown"))
            .flag("has_output", !text(report, "exercised_output").is_empty())
            .flag("proof_stale", standing.as_deref() == Some("stale"))
            .flag("proof_not_run", standing.as_deref() == Some("not_run"))
            .flag("proof_passed", standing.as_deref() == Some("passed")),
    )
}

pub fn by_question<'a>(
    state: &Value,
    keys: impl Iterator<Item = &'a String>,
) -> BTreeMap<String, Features> {
    keys.filter_map(|key| Some((key.clone(), features(state, key)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn state() -> Value {
        json!({
            "criteria": [{"id": "C7b", "check": "make parser", "text": "the parser (label: reads commas; reads quotes)"}],
            "report": {"exercised_exit": 0, "exercised_command": "make parser", "unestablished": [], "check_tests": ["reads_commas"]},
            "diff": "+fn reads quotes",
            "revision_proofs": [{"criterion": "C7b", "command": "make parser", "standing": "stale"}],
        })
    }

    #[test]
    fn each_question_reads_the_words_it_asks_about() -> Result<(), &'static str> {
        let quotes = features(&state(), "clause_1_1").ok_or("the second part")?;
        assert_eq!(quotes.get("words_in_diff"), Some(1.0));
        let commas = features(&state(), "clause_1_0").ok_or("the first part")?;
        assert_eq!(commas.get("words_in_diff"), Some(0.5));
        assert_eq!(commas.get("proof_stale"), Some(1.0));
        Ok(())
    }

    #[test]
    fn a_question_about_nothing_in_the_facts_has_no_features() {
        for key in ["clause_1_2", "criterion_2", "criterion_0", "other"] {
            assert_eq!(features(&state(), key), None, "{key}");
        }
    }

    #[test]
    fn an_exit_nobody_reported_is_missing() -> Result<(), &'static str> {
        let mut unread = state();
        unread["report"]["exercised_exit"] = Value::Null;
        let met = features(&unread, "criterion_1").ok_or("the criterion")?;
        assert_eq!(met.get("missing:exercise_is_green"), Some(1.0));
        assert_eq!(met.get("exercise_is_green"), None);
        Ok(())
    }
}
