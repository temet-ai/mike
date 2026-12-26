use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use serde_json::Value;

use super::*;
use crate::change_record::ShellRun;
use crate::change_record::watch::author::Window;
use crate::store::persistence::change_record::EditCall;

fn at(seconds: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::seconds(seconds)
}

fn run(session: i64, command: &str) -> ShellRun {
    ShellRun {
        session_id: session,
        tool_use_id: session * 10,
        started: at(100),
        finished: None,
        names_checkout: false,
        command: Some(command.to_owned()),
        cwd: None,
    }
}

fn facts(runs: Vec<ShellRun>) -> AuthorFacts {
    AuthorFacts {
        candidates: Vec::new(),
        path: "src/a.rs".to_owned(),
        calls: Vec::new(),
        runs: Arc::new(runs),
        changed: Window {
            from: at(98),
            to: at(102),
        },
        after_sha: Some("aa".to_owned()),
    }
}

fn wrote(session: i64) -> Authorship {
    Authorship::Proven {
        session,
        tool_use_id: session * 10,
        by: Proof::CommandText,
    }
}

#[test]
fn a_proven_author_among_several_is_an_example_that_does_not_show_the_proof() {
    let found = example(
        5,
        &wrote(7),
        &facts(vec![run(3, "cargo test"), run(7, "cat > src/a.rs <<E")]),
    );
    let found = found.map(|one| (one.item_key, one.target, one.features, one.incumbent));
    let Some((item, target, features, incumbent)) = found else {
        panic!("no example");
    };
    assert_eq!((item.as_str(), target.as_str()), ("change:5", "s7"));
    assert_eq!(incumbent, None);
    assert_eq!(features["opt/s7/names_path"], 1.0);
    let named: Vec<&String> = features
        .as_object()
        .into_iter()
        .flat_map(|f| f.keys())
        .collect();
    assert!(named.iter().all(|name| !name.contains("text")), "{named:?}");
    assert!(
        features
            .get("opt/unknown/none")
            .is_some_and(Value::is_number)
    );
}

#[test]
fn a_change_with_one_session_at_work_or_no_proof_is_no_example() {
    let alone = facts(vec![run(7, "cat > src/a.rs <<E")]);
    assert_eq!(example(5, &wrote(7), &alone), None);
    let both = facts(vec![run(3, "ls"), run(7, "cat > src/a.rs <<E")]);
    let named = Authorship::Shell {
        session: 7,
        named_by: Some(70),
    };
    assert_eq!(example(5, &named, &both), None);
}

fn edit(session: i64, tool_use_id: i64, failed: bool) -> EditCall {
    EditCall {
        session_id: session,
        tool_use_id,
        tool_name: "Write".to_owned(),
        at: at(100),
        ran_from: at(100),
        ran_to: Some(at(101)),
        failed: Some(failed),
        input: None,
    }
}

#[test]
fn an_example_names_every_session_and_tool_use_it_was_made_from() {
    let over_before_the_change = ShellRun {
        tool_use_id: 99,
        started: at(10),
        finished: Some(at(20)),
        ..run(3, "ls")
    };
    let mut known = facts(vec![
        run(3, "cargo test"),
        run(7, "cat > src/a.rs <<E"),
        over_before_the_change,
    ]);
    known.calls = vec![edit(3, 31, false), edit(3, 32, true), edit(5, 51, false)];
    let proof_seen_later = Authorship::Proven {
        session: 7,
        tool_use_id: 77,
        by: Proof::CommandText,
    };
    let ask = example(5, &proof_seen_later, &known).and_then(|found| found.ask);
    let named: BTreeSet<(String, String)> = ask
        .iter()
        .flat_map(|ask| ask["origins"].as_array().into_iter().flatten())
        .filter_map(|one| {
            Some((
                one["kind"].as_str()?.to_owned(),
                one["id"].as_str()?.to_owned(),
            ))
        })
        .collect();
    let of = |kind: &str| -> BTreeSet<&str> {
        named
            .iter()
            .filter(|(named, _)| named == kind)
            .map(|(_, id)| id.as_str())
            .collect()
    };
    assert_eq!(of("session"), BTreeSet::from(["3", "5", "7"]));
    assert_eq!(
        of("tool_use"),
        BTreeSet::from(["30", "31", "51", "70", "77"]),
        "the edits and commands shown, and the proof; not a failed edit or a command that had ended"
    );
}
