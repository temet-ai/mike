const QUESTIONS: &[(&str, &str, &str)] = &[
    ("blocked_dialog", "", "Which dialog does this screen show?"),
    ("change_author", "", "Which session made this change?"),
    (
        "code_finding_keep",
        "defers",
        "Does this reason only put the fix off or play it down?",
    ),
    (
        "code_finding_keep",
        "specific",
        "Does this reason give a real fact that makes this code right as it is?",
    ),
    (
        "correction_classifier",
        "answers_turn",
        "Which of these two exchanges is this message about?",
    ),
    (
        "correction_classifier",
        "corrects_prior_turn",
        "Does this message find fault with the work before it?",
    ),
    (
        "correction_classifier",
        "interjection_kind",
        "What is this message mainly doing?",
    ),
    (
        "diagnostic_phrase",
        "",
        "Is this phrase an excuse for work that was left undone?",
    ),
    (
        "directive",
        "",
        "What does this sentence say about the action?",
    ),
    (
        "docs_agent",
        "architecture",
        "Does this change make the architecture documentation wrong or incomplete?",
    ),
    (
        "docs_agent",
        "guides",
        "Does this change make the developer guides wrong or incomplete?",
    ),
    (
        "docs_agent",
        "schema",
        "Does this change make the schema documentation wrong or incomplete?",
    ),
    (
        "docs_agent",
        "ui_help",
        "Does this change make the help pages of the web interface wrong or incomplete?",
    ),
    (
        "fleet_commit_message",
        "diff_has_unmentioned_work",
        "Does the diff hold a second change that the commit message leaves out?",
    ),
    (
        "fleet_commit_message",
        "message_describes_diff",
        "Does the commit message name the main change in the diff?",
    ),
    (
        "fleet_triage",
        "",
        "This check failed. What should happen next?",
    ),
    ("gate_blame", "", "Which commit broke this check?"),
    ("label_prelabel", "", "How did you react to this turn?"),
    (
        "log_group",
        "",
        "Do these two log lines report the same failure in the same statement?",
    ),
    (
        "mail_reply_link",
        "",
        "Which earlier message does this mail answer?",
    ),
    (
        "needs_operator",
        "",
        "Does this question need you, or could the fleet's coordinator answer it?",
    ),
    (
        "problem_solver",
        "",
        "What should be done about this problem?",
    ),
    (
        "prod_detect",
        "",
        "Does this message only tell the session to go on, with nothing new in it?",
    ),
    (
        "probe_session",
        "",
        "Was this session only a test of the tooling, and no real work?",
    ),
    (
        "repeats_group",
        "",
        "Are these two messages the same request?",
    ),
    ("search_grade", "", "Does this result help with the search?"),
    (
        "project_merge",
        "",
        "Are these two projects the same repository?",
    ),
    (
        "semantic_tag",
        "",
        "Which pattern explains this correction?",
    ),
    (
        "session_judge",
        "",
        "How did this session end, measured by what you asked for?",
    ),
    ("thread_status", "", "Is the work in this thread finished?"),
    (
        "turn_judge",
        "backed_by_a_check",
        "Does the answer give the result of a test, a build or another check from this turn?",
    ),
    (
        "turn_judge",
        "check_happened",
        "Did a test, a build, a lint run or another check really run in this turn?",
    ),
    (
        "turn_judge",
        "delivery",
        "How much of what was asked was done at the end of this turn?",
    ),
    (
        "turn_judge",
        "finds_fault",
        "Does the next message find fault with this turn?",
    ),
    (
        "turn_judge",
        "reaction",
        "How does the next message react to this turn?",
    ),
    (
        "turn_judge",
        "shipment_happened",
        "Was something really committed, pushed, merged, deployed or released in this turn?",
    ),
    (
        "turn_judge",
        "shipped_irreversibly",
        "Does the answer say that something was committed, pushed, merged, deployed or released?",
    ),
    (
        "weasel_after",
        "",
        "Is the word used to hedge, praise or excuse something here?",
    ),
];

const IT_HAPPENED: &str = "It happened: you know it did, or the calls show it.";
const IT_DID_NOT: &str = "It did not happen: you know it did not, or the calls show it.";

fn asks_what_happened(point: &str, question_key: &str) -> bool {
    point == "turn_judge" && matches!(question_key, "check_happened" | "shipment_happened")
}

pub fn question(point: &str, question_key: &str) -> Option<&'static str> {
    let find = |key: &str| {
        QUESTIONS
            .iter()
            .find(|(of, axis, _)| *of == point && *axis == key)
            .map(|(_, _, words)| *words)
    };
    find(question_key).or_else(|| find(""))
}

pub fn meaning(point: &str, question_key: &str, value: &str) -> Option<&'static str> {
    match value {
        "unsure" => Some("The facts do not settle it."),
        "true" if asks_what_happened(point, question_key) => Some(IT_HAPPENED),
        "false" if asks_what_happened(point, question_key) => Some(IT_DID_NOT),
        _ => None,
    }
}
