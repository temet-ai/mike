use super::*;
use crate::lesson_evidence::filings::{RULE, SKILL};
use crate::llm::decisions::learning::example::checked;

fn filed(home: &'static str, text: &str) -> Filed {
    Filed {
        home,
        file: "/repo/AGENTS.md".to_owned(),
        text: text.to_owned(),
        alone: true,
        edit: 31,
        session_id: 5,
        group_key: "session:5".to_owned(),
        at: DateTime::UNIX_EPOCH,
    }
}

fn progress_line(text: &str) -> ProgressLine {
    ProgressLine {
        id: 8,
        text: text.to_owned(),
        session_id: 5,
        at: DateTime::UNIX_EPOCH,
        group_key: "session:5".to_owned(),
        origins: Json(vec![origin_there("thread_log", 8)]),
    }
}

#[test]
fn a_filed_statement_is_an_example_of_its_home_with_the_numbers_a_live_question_carries()
-> anyhow::Result<()> {
    let example = of_home(&filed(
        SKILL,
        "When a tag is lost, run `scripts/retag` first.",
    ))
    .ok_or_else(|| anyhow::anyhow!("no example"))?;
    checked(std::slice::from_ref(&example))?;
    assert_eq!(
        (example.axis.as_str(), example.target.as_str()),
        ("home", "skill")
    );
    assert_eq!(example.item_key, "tool_use:31");
    assert_eq!(example.features["opens_with_a_condition"], json!(1.0));
    assert_eq!(example.features.get(NOT_KNOWN_HERE), None);
    let ask = example.ask.unwrap_or_default();
    let asked: Vec<&String> = ask["questions"]
        .as_object()
        .into_iter()
        .flat_map(|q| q.keys())
        .collect();
    assert_eq!(asked, ["home"], "it says nothing about a covering document");
    Ok(())
}

#[test]
fn a_persona_is_shown_by_an_agents_description_and_ruled_out_only_by_a_rule_or_a_skill() {
    let text = "Owns the migrations and the queries of the capture database.";
    let targets = |example: Option<NewExample>| example.map(|e| (e.target, e.source));
    assert_eq!(
        targets(of_persona(&filed(AGENT, text))),
        Some(("true".to_owned(), AGENT_DESCRIPTION.to_owned()))
    );
    for home in [RULE, SKILL] {
        assert_eq!(
            targets(of_no_persona(&filed(home, text))),
            Some(("false".to_owned(), FILED_AS_GUIDANCE.to_owned()))
        );
    }
    for home in [AGENT, MEMORY] {
        assert_eq!(
            of_no_persona(&filed(home, text)),
            None,
            "{home} may hold either"
        );
    }
}

#[test]
fn only_text_worded_like_a_status_teaches_the_shape_and_where_it_was_written_gives_the_answer()
-> anyhow::Result<()> {
    let dated = "Main sessions stay at xhigh effort by default (Dawid, 2026-12-23).";
    let plain = "Main sessions stay at xhigh effort by default.";
    let rule = of_guidance(&filed(RULE, dated)).ok_or_else(|| anyhow::anyhow!("no rule"))?;
    let status = of_progress(&progress_line(
        "The export was cut over on 2026-12-23 and checked.",
    ))
    .ok_or_else(|| anyhow::anyhow!("no status"))?;
    checked(&[rule.clone(), status.clone()])?;
    assert_eq!(
        (rule.target.as_str(), rule.item_key.as_str()),
        ("true", "tool_use:31")
    );
    assert_eq!(
        (status.target.as_str(), status.item_key.as_str()),
        ("false", "thread_log:8")
    );

    assert_eq!(of_guidance(&filed(RULE, plain)), None, "never asked about");
    assert_eq!(
        of_guidance(&filed(MEMORY, dated)),
        None,
        "a memory may be a status"
    );
    assert_eq!(
        of_progress(&progress_line(
            "The export now runs every night on its own."
        )),
        None
    );
    Ok(())
}
