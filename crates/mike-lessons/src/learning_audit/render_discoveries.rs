use super::discovery::{Discovery, EarlierLesson, Overtaken, Sign, Signal};
use super::report::Report;
use super::rows::{int, rows, text};

const SHOWN: usize = 20;
const SESSION_PAGES: &str = "http://localhost:9990/sessions";

fn counted(count: i64, one: &str, many: &str) -> String {
    let word = if count == 1 { one } else { many };
    format!("{count} {word}")
}

fn times(count: usize, one: &str, many: &str) -> String {
    counted(i64::try_from(count).unwrap_or(i64::MAX), one, many)
}

fn request_link(session: &str, request: i64) -> String {
    format!("[{request}]({SESSION_PAGES}/{session}/requests/{request})")
}

fn evidence(session: &str, requests: &[i64]) -> String {
    let links = |ids: &[i64]| {
        ids.iter()
            .map(|id| request_link(session, *id))
            .collect::<Vec<_>>()
            .join(", ")
    };
    match requests {
        [first, middle @ .., last] if middle.len() > 2 => format!(
            "{}, {} between, {}",
            links(&[*first]),
            middle.len(),
            links(&[*last])
        ),
        _ => links(requests),
    }
}

fn reaction(found: &Discovery) -> &'static str {
    match found.reaction.as_deref() {
        Some("accepted") => "The reply after it accepted the turn.",
        Some("corrected") => "The reply after it corrected the turn.",
        Some("redirected") => "The reply after it changed the direction.",
        Some("no_response") => "Nobody replied to the turn.",
        _ => "No reaction is known.",
    }
}

fn earlier_lesson(lesson: &EarlierLesson) -> String {
    format!(
        " Lesson {} was saved while the check still failed; it went to {} afterwards.",
        lesson.lesson_id,
        counted(lesson.later_sessions, "other session", "other sessions"),
    )
}

fn what_happened(found: &Discovery) -> String {
    match found.signal {
        Signal::RecoveredCheck => {
            let hidden = if found.hidden_failures == 0 {
                String::new()
            } else {
                format!(
                    " ({} only in the output, the tool call reported success)",
                    found.hidden_failures
                )
            };
            let passed = found
                .passed
                .map_or_else(|| "passed".to_owned(), |count| format!("passed {count}"));
            format!(
                "`{}` failed {}{hidden} over {}, then {passed} after {}.",
                found.check.unwrap_or("check"),
                times(found.failed_runs, "time", "times"),
                times(found.turns, "turn", "turns"),
                times(found.changes, "change", "changes"),
            )
        }
        Signal::OtherRoute => {
            "A command stalled and another program answered for the same target.".to_owned()
        }
        Signal::CleanSuccess => {
            "A change was observed working and the turn was judged verified.".to_owned()
        }
    }
}

fn discovery_line(found: &Discovery) -> String {
    let more = if found.more_in_turn == 0 {
        String::new()
    } else {
        format!(
            " {} in the same turn.",
            times(found.more_in_turn, "more like it", "more like it")
        )
    };
    let worker = if found.agent_instance_id.is_some() {
        " By a subagent."
    } else {
        ""
    };
    format!(
        "- {}, turn {}: {}{worker} {}{}{more} Evidence: {}.",
        found.project,
        found.turn_id,
        what_happened(found),
        reaction(found),
        found
            .earlier_lessons
            .iter()
            .map(earlier_lesson)
            .collect::<String>(),
        evidence(&found.session_uuid, &found.request_ids),
    )
}

fn group(title: &str, signal: Signal, discoveries: &[Discovery]) -> Vec<String> {
    let found: Vec<&Discovery> = discoveries
        .iter()
        .filter(|found| found.signal == signal)
        .collect();
    let mut lines = vec![
        String::new(),
        format!("### {title}: {}", found.len()),
        String::new(),
    ];
    lines.extend(found.iter().take(SHOWN).map(|found| discovery_line(found)));
    if found.len() > SHOWN {
        lines.push(format!(
            "- {} more are in report.json, under discoveries.",
            found.len() - SHOWN
        ));
    }
    lines
}

pub(super) fn render_discoveries(report: &Report) -> Vec<String> {
    let survey = &report.discovery_survey;
    let mut lines = vec![
        String::new(),
        "## Work that went well and has no lesson".to_owned(),
        String::new(),
        format!(
            concat!(
                "Read from the tool calls and results of {}. These are places to read, not proven techniques: ",
                "the order of events does not show which change made the difference. ",
                "Left out: {} that took little work, and {} whose turn saved a lesson after the success."
            ),
            times(survey.sessions_read, "session", "sessions"),
            times(survey.quick_fixes, "fix", "fixes"),
            survey.already_saved,
        ),
    ];
    lines.extend(group(
        "A failing check that passed after changes",
        Signal::RecoveredCheck,
        &report.discoveries,
    ));
    lines.extend(group(
        "Another way to the same answer",
        Signal::OtherRoute,
        &report.discoveries,
    ));
    lines.extend(group(
        "Verified work without a failed check",
        Signal::CleanSuccess,
        &report.discoveries,
    ));
    lines
}

fn sign(advice: &Overtaken, sign: Sign) -> String {
    match sign {
        Sign::CheckPassedAfterSaving => advice.later_result.as_ref().map_or_else(
            || "a check passed after it was saved".to_owned(),
            |result| {
                format!(
                    "in the session it came from, `{}` failed when it was saved and passed later ({})",
                    result.check,
                    evidence(&result.session_uuid, &result.request_ids)
                )
            },
        ),
        Sign::FollowedAndDisputed => format!(
            "followed in {} and disputed in {}",
            counted(advice.used, "supply", "supplies"),
            counted(advice.disputed, "supply", "supplies"),
        ),
        Sign::GivenAfterReplacement => format!(
            "replaced by lesson {}, and still given {} in this window",
            advice
                .replacement_id
                .map_or_else(|| "unknown".to_owned(), |id| id.to_string()),
            counted(advice.supplies_after_replacement, "time", "times"),
        ),
    }
}

fn advice_line(advice: &Overtaken) -> String {
    let signs: Vec<String> = advice
        .signs
        .iter()
        .map(|seen| sign(advice, *seen))
        .collect();
    format!(
        concat!(
            "- Lesson {} ({}), given to {} in this window: {}. ",
            "{} uses, including {} followed by a dispute. {} corrections followed non-use, {} ignored, {} not applicable, {} not judged."
        ),
        advice.lesson_id,
        advice.project.as_deref().unwrap_or("no project"),
        counted(advice.sessions, "session", "sessions"),
        signs.join("; "),
        advice.used,
        advice.disputed,
        advice.corrected_anyway,
        advice.ignored,
        advice.not_applicable,
        advice.unjudged,
    )
}

pub(super) fn render_permissions(report: &Report) -> Vec<String> {
    let questions = rows(&report.data, "permission_questions");
    if questions.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![
        String::new(),
        "## When the operator questioned permission".to_owned(),
        String::new(),
        "Check the request, the action and the later question. A nearby lesson neither grants permission nor proves what prompted the action.".to_owned(),
    ];
    for row in questions.iter().take(SHOWN) {
        let link = |key| request_link(&text(row, "session_uuid"), int(row, key));
        lines.push(format!(
            "- Lessons {} at {}, possible action at {}, question at {}.",
            text(row, "lessons"),
            link("supplied"),
            link("action"),
            link("objection"),
        ));
    }
    lines
}

pub(super) fn render_overtaken(advice: &[Overtaken]) -> Vec<String> {
    let mut lines = vec![
        String::new(),
        format!("## Advice to read again: {}", advice.len()),
        String::new(),
        concat!(
            "Lessons given in this window whose record holds something that came after them. ",
            "A check that passed in one checkout says nothing about another, and a verdict is a model's reading, ",
            "so none of this shows that a lesson is wrong or did harm."
        )
        .to_owned(),
        String::new(),
    ];
    lines.extend(advice.iter().take(SHOWN).map(advice_line));
    if advice.len() > SHOWN {
        lines.push(format!(
            "- {} more are in report.json, under overtaken_advice.",
            advice.len() - SHOWN
        ));
    }
    lines
}
