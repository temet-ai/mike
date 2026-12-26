use super::prompt::user_message;
use super::span_text::{TURN_TOOL_BYTES, shown_turns, tool_lines};
use crate::store::persistence::supplied_items::{PendingVerdict, SpanTurn, TOOL_LINE_BYTES};
use crate::wire::genuine::PromptAuthor;

fn item(span: Vec<SpanTurn>) -> PendingVerdict {
    PendingVerdict {
        supplied_at: chrono::Utc::now(),
        source_revision: String::new(),
        item_id: 1,
        item_kind: "lesson".to_owned(),
        route: "proxy".to_owned(),
        chance: Some(1.0),
        item_text: "Finish the whole job: merge, pull, clean up the worktree.".to_owned(),
        lesson_id: Some(3),
        thread_id: None,
        session_id: 5,
        session_uuid: uuid::Uuid::nil(),
        turn_id: 9,
        asker: PromptAuthor::Person,
        user_prompt: Some("can you take it over and land it".to_owned()),
        final_reply: Some("Taken over; an agent is building SideNav.".to_owned()),
        tools_used: vec!["Agent".to_owned()],
        files_touched: Vec::new(),
        next_request_id: Some(41),
        next_message: Some("thanks".to_owned()),
        topic: None,
        supplied_tool_calls: vec!["Agent build SideNav".to_owned()],
        span,
        thread_call: None,
        receipt: None,
    }
}

fn machine_turn(id: i64, reply: &str, calls: Vec<String>) -> SpanTurn {
    SpanTurn {
        turn_id: id,
        opened_by: Some("machine".to_owned()),
        opening: format!("task notification {id}"),
        final_reply: reply.to_owned(),
        files: vec![format!("/repo/file{id}.rs")],
        tool_calls: calls,
    }
}

#[test]
fn user_message_lists_each_machine_turn_in_order_and_names_the_reply_the_next_message_follows() {
    let span = vec![
        machine_turn(
            10,
            "Merged PR #273.",
            vec!["Bash gh pr merge 273 --squash".to_owned()],
        ),
        machine_turn(
            11,
            "Worktree removed.",
            vec!["Bash git worktree remove ui".to_owned()],
        ),
    ];
    let text = user_message(&item(span));
    let supplied = text.find("<<<supplied turn: tool calls>>>\nAgent build SideNav");
    let first = text.find("<<<machine turn 1 of 2: opening (opened by machine)>>>");
    let first_calls = text.find("<<<machine turn 1 of 2: tool calls>>>\nBash gh pr merge 273");
    let first_reply = text.find("<<<machine turn 1 of 2: final reply>>>\nMerged PR #273.");
    let second = text.find("<<<machine turn 2 of 2: opening (opened by machine)>>>");
    let second_reply = text.find("<<<machine turn 2 of 2: final reply>>>\nWorktree removed.");
    let next = text.find("<<<operator's next message (after machine turn 2 of 2)>>>\nthanks");
    let order = [
        supplied,
        first,
        first_calls,
        first_reply,
        second,
        second_reply,
        next,
    ];
    assert!(order.iter().all(Option::is_some), "{text}");
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{text}");
}

#[test]
fn user_message_without_machine_turns_says_the_next_message_follows_the_supplied_turn() {
    let text = user_message(&item(Vec::new()));
    assert!(!text.contains("<<<machine turn"));
    assert!(text.contains("<<<operator's next message (after the supplied turn)>>>"));
}

#[test]
fn user_message_of_a_launcher_turn_names_both_prompts_as_the_programs() {
    let mut pending = item(Vec::new());
    pending.asker = PromptAuthor::Launcher;
    let text = user_message(&pending);
    assert!(text.contains("<<<program's prompt (written by the program that runs this session"));
    assert!(text.contains(
        "<<<program's next prompt, read in place of the operator's next message (after the supplied turn)>>>\nthanks"
    ));
    assert!(!text.contains("<<<operator"), "{text}");
}

#[test]
fn user_message_keeps_tool_lines_to_200_bytes_a_call_and_3kb_a_turn() {
    let calls: Vec<String> = (0..100)
        .map(|i| format!("Bash {i} {}", "y".repeat(500)))
        .collect();
    let text = user_message(&item(vec![machine_turn(10, "done", calls)]));
    let start = text
        .find("<<<machine turn 1 of 1: tool calls>>>\n")
        .map(|at| at + "<<<machine turn 1 of 1: tool calls>>>\n".len())
        .unwrap_or_default();
    let end = text
        .find("<<<end machine turn 1 of 1: tool calls>>>")
        .unwrap_or_default();
    let block = &text[start..end];
    assert!(block.len() <= TURN_TOOL_BYTES + 40, "{}", block.len());
    let lines: Vec<&str> = block.lines().collect();
    assert!(lines.iter().all(|line| line.len() <= TOOL_LINE_BYTES));
    assert!(
        lines
            .last()
            .is_some_and(|l| l.ends_with("more calls left out]"))
    );
}

#[test]
fn user_message_over_twenty_machine_turns_keeps_the_first_nineteen_and_the_last() {
    let span: Vec<SpanTurn> = (1..=25)
        .map(|i| machine_turn(i, &format!("reply {i}"), Vec::new()))
        .collect();
    let text = user_message(&item(span));
    assert!(text.contains("<<<machine turn 19 of 25: final reply>>>"));
    assert!(!text.contains("<<<machine turn 20 of 25"));
    assert!(text.contains("[machine turns 20 to 24 of 25 are left out]"));
    assert!(text.contains("<<<machine turn 25 of 25: final reply>>>\nreply 25"));
}

#[test]
fn tool_lines_cut_each_line_and_count_what_is_left_out() {
    let lines: Vec<String> = (0..10).map(|_| "z".repeat(300)).collect();
    let kept = tool_lines(&lines, 450);
    assert_eq!(kept.len(), 3);
    assert!(kept[..2].iter().all(|l| l.len() <= TOOL_LINE_BYTES));
    assert_eq!(kept[2], "[8 more calls left out]");
    assert!(tool_lines(&[], 450).is_empty());
}

#[test]
fn shown_turns_numbers_from_one_and_counts_the_left_out() {
    let span: Vec<SpanTurn> = (1..=5).map(|i| machine_turn(i, "r", Vec::new())).collect();
    let (shown, left_out) = shown_turns(&span, 3);
    let numbers: Vec<usize> = shown.iter().map(|s| s.number).collect();
    assert_eq!(numbers, vec![1, 2, 5]);
    assert_eq!(left_out, 2);
    let (all, none) = shown_turns(&span, 20);
    assert_eq!(all.len(), 5);
    assert_eq!(none, 0);
}
