use chrono::Duration;

use super::*;

const RULES: &str = "/repo/.claude/rules/deploy.md";
const TAG_FIRST: &str = "- Tag the image first, then push it from the main checkout.";
const TAG_FIRST_TEXT: &str = "Tag the image first, then push it from the main checkout.";

fn edit(id: i64, path: &str, before: &str, after: &str) -> GuidanceEdit {
    GuidanceEdit {
        id,
        tool: "Edit".to_owned(),
        path: path.to_owned(),
        session_id: 5,
        group_key: "session:5".to_owned(),
        at: DateTime::UNIX_EPOCH + Duration::minutes(id),
        before: before.to_owned(),
        after: after.to_owned(),
        proposed: false,
    }
}

fn added(id: i64, path: &str, passage: &str) -> GuidanceEdit {
    edit(id, path, "## Deploys", &format!("## Deploys\n\n{passage}"))
}

fn brief(filed: &[Filed]) -> Vec<(i64, &str, &str, bool)> {
    filed
        .iter()
        .map(|f| (f.edit, f.home, f.text.as_str(), f.alone))
        .collect()
}

#[test]
fn home_of_a_path_is_the_kind_of_file_and_nothing_outside_the_files_in_use() {
    let homes = [
        "/repo/.claude/rules/deploy.md",
        "/repo/AGENTS.md",
        "/home/u/.claude/skills/desk/SKILL.md",
        "/repo/.claude/agents/db-dev.md",
        "/home/u/.claude/projects/-repo/memory/tags.md",
        "/home/u/.claude/projects/-repo/memory/MEMORY.md",
        "/repo/docs/deploy.md",
        "/tmp/try/AGENTS.md",
        "/repo/crates/x/fixtures/AGENTS.md",
    ]
    .map(home_of);
    let known = [
        Some(RULE),
        Some(RULE),
        Some(SKILL),
        Some(AGENT),
        Some(MEMORY),
    ];
    assert_eq!(homes[..5], known);
    assert_eq!(homes[5..], [None; 4]);
}

#[test]
fn passages_join_wrapped_lines_and_split_at_items_headings_and_gaps() {
    let text = "# Title\nOne line\nthat goes on.\n\n- first item\n  goes on\n- second\n2. third\n| a | b |\nafter";
    assert_eq!(
        passages(text),
        [
            "# Title",
            "One line that goes on.",
            "first item goes on",
            "second",
            "third",
            "| a | b |",
            "after"
        ]
    );
}

#[test]
fn still_filed_keeps_one_added_statement_with_its_home() {
    let filed = still_filed(&[added(1, RULES, TAG_FIRST)]);
    assert_eq!(brief(&filed), [(1, RULE, TAG_FIRST_TEXT, true)]);
}

#[test]
fn still_filed_marks_statements_that_were_not_added_on_their_own() {
    let two = format!("{TAG_FIRST}\n- Then wait for the health check of every machine.");
    let filed = still_filed(&[added(1, RULES, &two)]);
    assert_eq!(
        filed.iter().map(|f| f.alone).collect::<Vec<_>>(),
        [false, false]
    );

    let reworded = edit(2, RULES, "- Push the image.", TAG_FIRST);
    assert_eq!(
        brief(&still_filed(&[reworded])),
        [(2, RULE, TAG_FIRST_TEXT, false)]
    );
}

#[test]
fn still_filed_drops_a_statement_that_was_taken_out_or_written_over() {
    let filing = added(1, RULES, TAG_FIRST);
    let taken_out = edit(2, RULES, TAG_FIRST, "");
    assert!(still_filed(&[filing.clone(), taken_out]).is_empty());

    let written_over = GuidanceEdit {
        tool: "Write".to_owned(),
        ..edit(2, RULES, "", "# Deploys\n\nNothing here yet.")
    };
    assert!(still_filed(&[filing.clone(), written_over]).is_empty());

    let kept = GuidanceEdit {
        tool: "Write".to_owned(),
        ..edit(2, RULES, "", &format!("# Deploys\n\n{TAG_FIRST}"))
    };
    assert_eq!(still_filed(&[filing, kept]).len(), 1);
}

#[test]
fn still_filed_counts_a_statement_once_over_checkouts_and_never_with_two_homes() {
    let in_a_worktree = "/repo/.claude/worktrees/fix/.claude/rules/deploy.md";
    let filing = added(1, in_a_worktree, TAG_FIRST);
    let again = added(2, RULES, TAG_FIRST);
    let filed = still_filed(&[filing.clone(), again]);
    assert_eq!(brief(&filed), [(1, RULE, TAG_FIRST_TEXT, true)]);

    let taken_out = edit(3, RULES, TAG_FIRST, "");
    assert!(still_filed(&[filing.clone(), taken_out]).is_empty());

    let elsewhere = added(2, "/repo/.claude/skills/ship/SKILL.md", TAG_FIRST);
    assert!(still_filed(&[filing, elsewhere]).is_empty());
}

#[test]
fn still_filed_leaves_out_what_mike_proposed_and_what_is_no_statement() {
    let proposed = GuidanceEdit {
        proposed: true,
        ..added(1, RULES, TAG_FIRST)
    };
    let heading = added(
        2,
        RULES,
        "## How to tag an image before it is pushed anywhere",
    );
    let short = added(3, RULES, "- Tag first.");
    assert!(still_filed(&[proposed, heading, short]).is_empty());
}

#[test]
fn agents_described_keeps_the_newest_description_of_each_agent() {
    let path = "/repo/.claude/agents/db-dev.md";
    let first = "description: Designs and owns the migrations of the capture database.";
    let newer = "description: \"Owns the migrations and the queries of the capture database.\"";
    let written = GuidanceEdit {
        tool: "Write".to_owned(),
        ..edit(
            1,
            path,
            "",
            &format!("---\nname: db-dev\n{first}\n---\nYou own it."),
        )
    };
    let described = agents_described(&[written.clone(), edit(2, path, first, newer)]);
    let newest = "Owns the migrations and the queries of the capture database.";
    assert_eq!(brief(&described), [(2, AGENT, newest, true)]);

    let same = edit(
        2,
        path,
        &format!("{first}\nmodel: opus"),
        &format!("{first}\nmodel: haiku"),
    );
    assert_eq!(agents_described(&[written, same])[0].edit, 1);
    let a_skill = edit(3, "/repo/.claude/skills/ship/SKILL.md", "", first);
    assert!(agents_described(&[a_skill]).is_empty());
}
