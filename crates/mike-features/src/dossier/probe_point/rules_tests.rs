use chrono::{DateTime, Utc};
use serde_json::json;

use super::features;
use super::rules::{ObservedWork, Settled, settle};

fn work() -> ObservedWork {
    ObservedWork {
        session_id: 1,
        tool_calls: 5,
        operator_prompts: 1,
        ..ObservedWork::default()
    }
}

fn at(seconds: i64) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(seconds, 0)
}

#[test]
fn settle_a_commit_or_a_third_prompt_is_real_work() {
    let committed = ObservedWork {
        commits: 1,
        ..work()
    };
    let followed_up = ObservedWork {
        operator_prompts: 3,
        ..work()
    };
    assert_eq!(settle(&committed), Some(Settled::RealWork));
    assert_eq!(settle(&followed_up), Some(Settled::RealWork));
}

#[test]
fn settle_work_in_a_session_a_program_drives_makes_it_nobodys_own_session() {
    let driven = ObservedWork {
        commits: 3,
        driven_by_a_program: true,
        ..work()
    };
    assert_eq!(settle(&driven), None);
}

#[test]
fn settle_a_single_turn_or_an_edit_alone_stays_open() {
    let edited = ObservedWork {
        edits: 2,
        operator_prompts: 2,
        ..work()
    };
    assert_eq!(settle(&work()), None);
    assert_eq!(settle(&edited), None);
}

#[test]
fn settle_a_declared_test_needs_the_whole_word_and_yields_to_real_work() {
    let named = |name: &str, commits| ObservedWork {
        declared: Some(name.to_owned()),
        commits,
        ..work()
    };
    assert_eq!(
        settle(&named("let-through-check", 0)),
        Some(Settled::DeclaredTest)
    );
    assert_eq!(settle(&named("latest-checkout", 0)), None);
    assert_eq!(
        settle(&named("let-through-check", 1)),
        Some(Settled::RealWork)
    );
}

#[test]
fn real_since_is_the_first_event_that_shows_it() {
    let both = ObservedWork {
        first_commit_at: at(50),
        third_prompt_at: at(20),
        ..work()
    };
    assert_eq!(both.real_since(), at(20));
    assert_eq!(work().real_since(), None);
}

#[test]
fn features_are_the_same_for_the_same_item_and_finite() {
    let item = json!({
        "first_prompt": "Reply with ready",
        "folder": "/home/a/.cache/live/idle",
        "launched_by": null,
        "tool_calls": 0,
        "probe_pattern_matched": false,
    });
    let numbers = features::of(&item);
    assert_eq!(numbers, features::of(&item));
    assert_eq!(numbers["folder_for_tests"], json!(1.0));
    assert_eq!(numbers["asks_for_a_fixed_reply"], json!(1.0));
    assert_eq!(numbers["launcher_unknown"], json!(1.0));
    assert!(
        numbers
            .values()
            .all(|v| v.as_f64().is_some_and(f64::is_finite))
    );
}
