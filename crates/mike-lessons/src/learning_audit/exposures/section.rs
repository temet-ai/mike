use serde_json::Value;

use super::super::rows::{float, int, rows, text};

const SHOWN_REVISION: usize = 8;

pub(super) fn section(comparisons: &Value) -> Vec<String> {
    let mut lines = vec![
        String::new(),
        "## Optional advice: given and held back".to_owned(),
        String::new(),
    ];
    if text(comparisons, "state") != "read" {
        lines.push(format!("Not available: {}.", text(comparisons, "reason")));
        return lines;
    }
    lines.extend(coverage(comparisons));
    let groups = rows(comparisons, "groups");
    if groups.is_empty() {
        lines.push("- No lesson was both given and held back in the same project, for the same model and in the same wording.".to_owned());
    } else {
        lines.extend(table(groups));
        lines.extend(differences(groups));
    }
    lines.extend([
        String::new(),
        "What these records cannot say:".to_owned(),
        String::new(),
    ]);
    lines.extend(
        rows(comparisons, "limits")
            .iter()
            .filter_map(Value::as_str)
            .map(|limit| format!("- {limit}")),
    );
    lines
}

fn coverage(comparisons: &Value) -> Vec<String> {
    let none = Value::Null;
    let asked = comparisons.get("asked").unwrap_or(&none);
    let tasks = comparisons.get("tasks").unwrap_or(&none);
    vec![
        concat!(
            "Tasks in which the situation a lesson is about had come up before mike gave the lesson or held it back. ",
            "These are observations of ordinary work. They do not show that a lesson helped or did harm."
        )
        .to_owned(),
        String::new(),
        format!(
            "- The selector was asked about lessons {} times: the situation had come up {} times, had not {} times, and was not recorded {} times.",
            int(asked, "lessons"),
            int(asked, "situation_came_up"),
            int(asked, "situation_absent"),
            int(asked, "situation_not_recorded"),
        ),
        format!(
            "- Tasks with such an opportunity: {}, of which {} are shown side by side below.",
            int(tasks, "tasks"),
            int(tasks, "compared"),
        ),
        format!(
            "- Left out: {} seen on one side only, {} both given the lesson and held back from it, {} that had the lesson already, {} where a chosen lesson was not seen to arrive in time, {} where a held lesson arrived anyway, {} without a recorded turn.",
            int(tasks, "only_one_side"),
            int(tasks, "given_and_held_back"),
            int(tasks, "already_there"),
            int(tasks, "not_delivered"),
            int(tasks, "reached_anyway"),
            int(tasks, "no_turn"),
        ),
    ]
}

fn table(groups: &[Value]) -> Vec<String> {
    let mut lines = vec![
        String::new(),
        concat!(
            "Each cell reads given / let through / held back, and counts only the tasks where that outcome is known. ",
            "Let through means the selector held the lesson back and a draw sent it anyway. ",
            "Its counts are shown, but no difference is stated for it, because the chance in that draw differs between sessions and is seldom recorded for a lesson that stayed back."
        )
        .to_owned(),
        String::new(),
        "| Project | Model | Lesson | Revision | Tasks | Followed | Followed, then corrected on it | Not followed, then corrected on it | Turn corrected | Last check failed | Median output tokens |".to_owned(),
        "|---|---|---:|---|---:|---:|---:|---:|---:|---:|---:|".to_owned(),
    ];
    lines.extend(groups.iter().map(|group| {
        let revision: String = text(group, "revision")
            .chars()
            .take(SHOWN_REVISION)
            .collect();
        format!(
            "| {} | {} | {} | {revision} | {} | {} | {} | {} | {} | {} | {} |",
            text(group, "project"),
            text(group, "model"),
            text(group, "lesson_id"),
            sides(group, |figures| int(figures, "tasks").to_string()),
            sides(group, |figures| used(
                figures,
                "followed",
                &["followed", "not_followed"]
            )),
            sides(group, |figures| used(
                figures,
                "followed_then_corrected",
                &["followed"]
            )),
            sides(group, |figures| used(
                figures,
                "not_followed_then_corrected",
                &["not_followed"]
            )),
            sides(group, |figures| seen(
                figures.get("reaction"),
                "corrected",
                &["corrected", "redirected", "accepted"]
            )),
            sides(group, |figures| seen(
                figures.get("check_after_last_change"),
                "failed",
                &["failed", "passed"]
            )),
            sides(group, tokens),
        )
    }));
    lines
}

fn sides(group: &Value, cell: impl Fn(&Value) -> String) -> String {
    ["supplied", "let_through", "quiet"]
        .map(|arm| match group.get(arm) {
            Some(figures) if int(figures, "tasks") > 0 => cell(figures),
            _ => "-".to_owned(),
        })
        .join(" / ")
}

fn used(figures: &Value, key: &str, known: &[&str]) -> String {
    match figures.get("usage") {
        None | Some(Value::Null) => "-".to_owned(),
        usage => seen(usage, key, known),
    }
}

fn seen(outcomes: Option<&Value>, key: &str, known: &[&str]) -> String {
    let Some(outcomes) = outcomes else {
        return "unknown".to_owned();
    };
    match known.iter().map(|name| int(outcomes, name)).sum::<i64>() {
        0 => "unknown".to_owned(),
        whole => format!("{} of {whole}", int(outcomes, key)),
    }
}

fn tokens(figures: &Value) -> String {
    figures
        .pointer("/whole_turn_medians/output_tokens")
        .and_then(Value::as_f64)
        .map_or_else(|| "unknown".to_owned(), |tokens| format!("{tokens:.0}"))
}

fn differences(groups: &[Value]) -> Vec<String> {
    let mut lines: Vec<String> = groups
        .iter()
        .flat_map(|group| {
            rows(group, "differences")
                .iter()
                .filter(|difference| text(difference, "state") == "measured")
                .map(|difference| difference_line(group, difference))
        })
        .collect();
    if lines.is_empty() {
        lines.push("- No group has enough tasks with a known outcome on both sides to state a difference. The counts needed are in report.json.".to_owned());
    }
    lines.insert(0, String::new());
    lines
}

fn difference_line(group: &Value, difference: &Value) -> String {
    let points = |key: &str| format!("{:+.1}", float(difference, key) * 100.0);
    let outcome = match text(difference, "outcome").as_str() {
        "corrected" => "turns corrected",
        _ => "last check failed",
    };
    format!(
        "- Lesson {} in {} on {}, given by the selector against held back, {outcome}: {} points (95% interval {} to {}).",
        text(group, "lesson_id"),
        text(group, "project"),
        text(group, "model"),
        points("given_minus_quiet"),
        points("low"),
        points("high"),
    )
}

#[cfg(test)]
#[path = "section_tests.rs"]
mod tests;
