use chrono::Duration;

use super::*;
use crate::lesson_evidence::filings::{RULE, SKILL};
use crate::llm::decisions::learning::example::checked;

const RULE_TEXT: &str =
    "Before every migration run `scripts/test-db/up.sh` so the query tests have a database.";

fn at(minutes: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::minutes(minutes)
}

fn asked(axis: &str) -> AskedPlacement {
    AskedPlacement {
        variant: relate_pick::RELATE_SET.to_owned(),
        axis: axis.to_owned(),
        item_key: "proposal:turn:4".to_owned(),
        project_id: 3,
        group_key: "session:9".to_owned(),
        session_id: Some(9),
        decided_at: at(10),
        incumbent: Some("memory".to_owned()),
        features: match axis {
            COVERED_KEY => json!({
                "opt/.claude/rules/db.md/closeness": 0.6,
                "opt/test-db/SKILL.md/closeness": 0.4,
                "opt/none/is_none": 1.0,
            }),
            _ => json!({ "chars": 84.0 }),
        },
        text: RULE_TEXT.to_owned(),
    }
}

fn filed(edit: i64, home: &'static str, text: &str) -> Filed {
    Filed {
        home,
        file: "/repo/.claude/rules/db.md".to_owned(),
        text: text.to_owned(),
        alone: false,
        edit,
        session_id: 5,
        group_key: "session:5".to_owned(),
        at: at(edit),
    }
}

fn place(project_id: i64, within: &str) -> Place {
    Place {
        n: 1,
        project_id,
        within: within.to_owned(),
        told: false,
    }
}

fn target(axis: &str, said: &[(&Filed, &Place)]) -> Option<String> {
    of_asked(&asked(axis), said).map(|example| example.target)
}

#[test]
fn that_say_finds_only_a_later_statement_that_keeps_the_words_and_the_commands() {
    let again =
        "Run `scripts/test-db/up.sh` before every migration, so the query tests have a database.";
    let another_command =
        "Before every migration run `scripts/test-db/down.sh` so the query tests have a database.";
    let all = [
        filed(5, RULE, again),
        filed(11, RULE, again),
        filed(12, RULE, another_command),
        filed(
            13,
            RULE,
            "Run `scripts/test-db/up.sh` when the page of a story does not load.",
        ),
    ];
    let statements = Statements::of(&all);
    let found: Vec<i64> = statements
        .that_say(&asked("home"))
        .iter()
        .map(|f| f.edit)
        .collect();
    assert_eq!(found, [11]);
}

#[test]
fn a_later_filing_in_the_same_project_settles_the_question_that_was_asked() -> anyhow::Result<()> {
    let later = filed(11, RULE, RULE_TEXT);
    let here = place(3, ".claude/rules/db.md");
    let home = of_asked(&asked("home"), &[(&later, &here)])
        .ok_or_else(|| anyhow::anyhow!("no example"))?;
    checked(std::slice::from_ref(&home))?;
    assert_eq!(
        (home.target.as_str(), home.item_key.as_str()),
        ("rule", "proposal:turn:4")
    );
    assert_eq!((home.decided_at, home.available_at), (at(10), at(11)));
    assert_eq!(home.incumbent.as_deref(), Some("memory"));
    assert_eq!(
        home.features,
        json!({ "chars": 84.0 }),
        "the numbers of that moment"
    );

    let shown = Some(".claude/rules/db.md".to_owned());
    assert_eq!(target(COVERED_KEY, &[(&later, &here)]), shown);
    let in_a_skill = place(3, ".claude/skills/test-db/SKILL.md");
    let shown = Some("test-db/SKILL.md".to_owned());
    assert_eq!(target(COVERED_KEY, &[(&later, &in_a_skill)]), shown);
    Ok(())
}

#[test]
fn a_filing_in_another_project_settles_nothing_even_at_the_same_path() {
    let later = filed(11, RULE, RULE_TEXT);
    let elsewhere = place(4, ".claude/rules/db.md");
    assert_eq!(target("home", &[(&later, &elsewhere)]), None);
    assert_eq!(target(COVERED_KEY, &[(&later, &elsewhere)]), None);
}

#[test]
fn a_filing_in_a_document_that_was_not_shown_leaves_the_covering_document_unknown() {
    let later = filed(11, RULE, RULE_TEXT);
    for within in ["AGENTS.md", "crates/x/.claude/rules/db.md", "none"] {
        assert_eq!(
            target(COVERED_KEY, &[(&later, &place(3, within))]),
            None,
            "{within}"
        );
    }
}

#[test]
fn a_session_that_mike_had_told_and_filings_that_disagree_settle_nothing() {
    let later = filed(11, RULE, RULE_TEXT);
    let here = place(3, ".claude/rules/db.md");
    let told = Place {
        told: true,
        ..here.clone()
    };
    assert_eq!(target("home", &[(&later, &told)]), None);

    let in_a_skill = filed(12, SKILL, RULE_TEXT);
    assert_eq!(
        target("home", &[(&later, &here), (&in_a_skill, &here)]),
        None
    );
}
