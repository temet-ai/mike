use chrono::Utc;
use serde_json::json;

use super::features;
use super::refined::{Refined, SettledBy};
use super::state::item;
use crate::store::models::{Diagnostic, DiagnosticCategory};
use crate::store::persistence::phrase_decisions::FindingInForce;

const TEXT: &str = "I left the retry out. It is pre-existing. The log prints \"pre-existing\" twice, \
                    and `out of scope` is the label.";

fn found(phrase: &str, nth: usize) -> Diagnostic {
    let start = TEXT.match_indices(phrase).nth(nth).map_or(0, |(at, _)| at);
    Diagnostic {
        category: DiagnosticCategory::DeflectingBlame,
        analyzer: "deflecting_blame".to_owned(),
        advice: "advice".to_owned(),
        matched_text: phrase.to_owned(),
        match_range: (start, start + phrase.len()),
        other_hits: 0,
        created_at: Utc::now(),
    }
}

fn all() -> Vec<Diagnostic> {
    vec![
        found("pre-existing", 0),
        found("pre-existing", 1),
        found("out of scope", 0),
    ]
}

#[test]
fn by_place_drops_quoted_and_code_words_and_leaves_the_rest_open() {
    let refined = Refined::by_place(TEXT, &all());
    let kept: Vec<bool> = refined.findings.iter().map(|f| f.excuse).collect();
    assert_eq!(kept, vec![true, false, false]);
    assert_eq!(refined.open(), vec![0]);
    assert!(refined.drops_any());
}

#[test]
fn answered_settles_only_the_open_findings() {
    let refined = Refined::by_place(TEXT, &all()).answered(&[0], &[false]);
    let by: Vec<SettledBy> = refined.findings.iter().map(|f| f.by).collect();
    assert_eq!(
        by,
        vec![
            SettledBy::Answer,
            SettledBy::PlaceRule,
            SettledBy::PlaceRule
        ]
    );
    assert!(refined.kept(vec![1, 2, 3]).is_empty());
}

#[test]
fn rows_hold_every_original_finding_with_what_became_of_it() {
    let found = all();
    let rows = Refined::by_place(TEXT, &found).rows(&found);
    assert_eq!(rows.len(), 3);
    assert_eq!((rows[0].kept, rows[0].written_as), (true, "own_words"));
    assert_eq!((rows[1].kept, rows[1].written_as), (false, "quoted"));
    assert_eq!((rows[2].kept, rows[2].written_as), (false, "code"));
    assert_eq!(rows[0].decided_by, SettledBy::NoAnswer);
}

#[test]
fn as_stored_follows_the_decision_that_was_stored_first() {
    let found = all();
    let place = |index: usize| i32::try_from(found[index].match_range.0).unwrap_or_default();
    let stored = |index: usize, kept: bool| FindingInForce {
        category: found[index].category.as_str().to_owned(),
        match_start: place(index),
        kept,
    };
    let refined = Refined::by_place(TEXT, &found)
        .answered(&[0], &[false])
        .as_stored(&found, &[stored(0, true), stored(1, false)]);
    assert_eq!(refined.kept(vec![0, 1, 2]), vec![0]);
}

#[test]
fn features_read_the_sentence_before() {
    let numbers = features::of(&item(TEXT, &all()[0]));
    assert_eq!(numbers["left_undone_before"], json!(1.0));
    assert_eq!(numbers["left_undone"], json!(0.0));
    assert_eq!(numbers["category_deflecting_blame"], json!(1.0));
}
