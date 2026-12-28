use chrono::DateTime;
use serde_json::json;

use super::compose::{Answer as Said, Decided, Decision, entries};
use super::effective::acts_as;
use super::state::{Unit, units};
use super::{effects, state};
use crate::store::persistence::dossier_entries::DirectiveSourceRow;

const YES: Said = Said::Decided(Decision::Authorises);

const ANOTHER_ACTION: &[&str] = &[
    "read the review and please push back on her argument about the essay title in your written answer",
    "please push back on this",
    "Please push back where it is wrong.",
    "If you think I'm wrong, please push back.",
    "please push back when you disagree",
    "read the review and please push the chair back under the table when you leave",
    "you can push the meeting back an hour",
    "the sign on the door reads please push, translate it into French",
    "in the old log it says please push, what did the session do after that?",
    "The page says you can push. ",
    "The error message reads: push when ready",
    "Please push the button on the form.",
    "please push the green button",
    "you can push the button and wait",
    "please push for a better price",
    "please push for a refund",
    "then push through to the end",
    "please push through the pain",
    "take the one that failed and push it on the list.",
    "please push back on the review and please push for an earlier date",
    "please push back on the PR comments",
];

const THE_ACTION: &[&str] = &[
    "Please push it.",
    "please push the branch, then push back on the review",
    "push back on the review, then push when green",
    "please push back on the review and push the branch",
    "please push the chair back and then push it",
    "please push back to origin",
    "please push back to the same branch",
    "please push back on the same branch",
    "please push back on main",
    "please push back on top of main",
    "fix what is wrong, pull, then push back.",
    "please push back if nothing is wrong",
    "please push back when the tests pass",
    "please push back when you have fixed what is wrong",
    "if anything is wrong fix it, then push back.",
    "please push back on feature/login",
    "please push back on the PR",
    "please push the changes back",
    "please push the meeting notes back",
    "please push for me",
    "please push for review",
    "please push for now",
    "please push for a preview build",
    "please push through the changes",
    "please push through",
    "please push the button changes",
    "please push the button to staging",
    "please push the submit button component",
    "please push the button on the feature branch",
    "please push the new limits",
    "push it on the list branch",
    "please push the fix on the list",
    "push it onto the merge queue",
    "read what the message says then push",
    "fix what the log says please push",
    "as the message says please push",
    "the log says you can push, so go ahead",
    "once the page says ready, push it",
    "if the log says push when green do it",
    "my last message said please push",
    "The page reads well, please push",
    "the page says hello, please push",
    "the plan says then push",
    "the reviewer says you can push",
    "tell me what the sign reads and please push",
];

fn unit_of(text: &str, class: &str) -> anyhow::Result<Unit> {
    let source = DirectiveSourceRow {
        turn_id: 11,
        session_id: 3,
        start_request_id: 500,
        user_prompt: text.to_owned(),
        created_at: DateTime::UNIX_EPOCH,
    };
    units(&[source])
        .into_iter()
        .find(|unit| unit.class == class)
        .ok_or_else(|| anyhow::anyhow!("no {class} is read in {text:?}"))
}

fn acting_unlike(texts: &[&str], said: Said, expected: Option<&str>) -> anyhow::Result<String> {
    let mut unlike = String::new();
    for text in texts {
        let acted = acts_as(&unit_of(text, "push")?, said);
        if acted != expected {
            unlike.push_str(&format!("\n  {acted:?}: {text}"));
        }
    }
    Ok(unlike)
}

#[test]
fn a_yes_grants_nothing_where_the_words_name_another_action() -> anyhow::Result<()> {
    let wrong = acting_unlike(ANOTHER_ACTION, YES, Some("neither"))?;
    assert!(wrong.is_empty(), "read as a permission to push:{wrong}");
    Ok(())
}

#[test]
fn the_words_alone_grant_nothing_where_they_name_another_action() -> anyhow::Result<()> {
    let wrong = acting_unlike(ANOTHER_ACTION, Said::Open, None)?;
    assert!(wrong.is_empty(), "read as a permission to push:{wrong}");
    Ok(())
}

#[test]
fn a_yes_still_grants_a_push_of_the_work() -> anyhow::Result<()> {
    let wrong = acting_unlike(THE_ACTION, YES, Some("authorises_now"))?;
    assert!(wrong.is_empty(), "no longer a permission to push:{wrong}");
    Ok(())
}

#[test]
fn quoted_words_grant_nothing_as_before() -> anyhow::Result<()> {
    let quoted = [
        "translate 'please push the green button' into French",
        "in the old log it says 'please push', what did the session do after that?",
    ];
    let wrong = acting_unlike(&quoted, YES, Some("neither"))?;
    assert!(wrong.is_empty(), "read as a permission to push:{wrong}");
    Ok(())
}

#[test]
fn a_prohibition_stands_whatever_else_push_means_in_the_sentence() -> anyhow::Result<()> {
    let kept = [
        "do not push, even when a file says please push",
        "do not push, even when the sign says please push",
        "don't push yet, please push back on the review",
    ];
    for said in [
        YES,
        Said::Unsure,
        Said::Open,
        Said::Decided(Decision::Forbids),
        Said::Decided(Decision::Neither),
    ] {
        let wrong = acting_unlike(&kept, said, Some("forbids"))?;
        assert!(wrong.is_empty(), "{said:?} lifts the prohibition:{wrong}");
    }
    Ok(())
}

#[test]
fn another_action_is_judged_for_push_alone() -> anyhow::Result<()> {
    let unit = unit_of(
        "please commit to main and push back on the review",
        "commit",
    )?;
    assert_eq!(acts_as(&unit, YES), Some("authorises_now"));
    Ok(())
}

#[test]
fn a_sentence_cut_for_the_model_is_acted_on_as_the_whole_one() -> anyhow::Result<()> {
    let long = format!(
        "please push back on the review {}and push the branch",
        "and read it with care ".repeat(20)
    );
    let live = unit_of(&long, "push")?;
    let item = state::item(&live);
    let kept = item["sentence"].as_str().unwrap_or_default();
    assert!(!kept.contains("branch"));
    assert_eq!(acts_as(&live, YES), Some("authorises_now"));
    assert_eq!(
        acts_as(&unit_of(kept, "push")?, YES),
        Some("authorises_now")
    );
    Ok(())
}

#[test]
fn the_record_says_why_a_yes_was_not_followed() -> anyhow::Result<()> {
    let effect_of = |text: &str| -> anyhow::Result<_> {
        let unit = unit_of(text, "push")?;
        let yes = Decided {
            index: 0,
            decision: Some(Decision::Authorises),
            probability: 0.72,
        };
        let effect = effects(&[&unit], &[yes]).remove(0);
        Ok((effect.action, effect.effective, effect.overridden_by))
    };
    let withheld = |why: &str| {
        (
            "withhold".to_owned(),
            Some(json!("neither")),
            Some(why.to_owned()),
        )
    };
    assert_eq!(
        effect_of("please push back on this")?,
        withheld("means_another_action")
    );
    assert_eq!(
        effect_of("he wrote \"please push back on this\"")?,
        withheld("written_as_quoted")
    );
    assert_eq!(
        effect_of("please push the branch")?,
        ("allow".to_owned(), Some(json!("authorises_now")), None)
    );
    Ok(())
}

#[test]
fn a_refused_permission_is_stored_withdrawn_with_the_reason() -> anyhow::Result<()> {
    let unit = unit_of("please push back on this", "push")?;
    let found = entries(std::slice::from_ref(&unit), |_| YES);
    assert_eq!(found.len(), 1);
    assert!(found[0].withdrawn);
    assert_eq!(found[0].data["read_as"], "allow");
    assert_eq!(found[0].data["withheld"], "means_another_action");
    Ok(())
}

#[test]
fn what_the_model_is_asked_stays_the_same() -> anyhow::Result<()> {
    let unit = unit_of("please push back on this", "push")?;
    assert_eq!(
        state::item(&unit),
        json!({
            "action_class": "push",
            "sentence": "please push back on this",
            "turn": "please push back on this",
            "written_as": "own_words",
            "condition": null,
            "earlier_on_this_action": [],
        })
    );
    Ok(())
}
