use serde::Serialize;

use super::ours::routes::Lane;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Point {
    pub point: &'static str,
    pub variants: &'static [&'static str],
    pub subject: &'static str,
    pub consumer: &'static str,
    pub evidence: &'static str,
    pub fallback: &'static str,
    pub metric: &'static str,
    pub lane: Lane,
}

pub const RETIRED: &[&str] = &[
    "commit_message",
    "criteria_contract",
    "criteria_source",
    "ended_on",
    "note_gate",
    "rule_check",
    "steerer_checklist",
    "step_class",
    "text_origin",
    "turn_guard_precheck",
    "verifier_precheck",
    "wake_recheck",
];

pub fn get(name: &str) -> Option<&'static Point> {
    POINTS.iter().find(|spec| spec.point == name)
}

macro_rules! point {
    ($name:literal, $lane:ident, $variants:expr, $unit:literal, $consumer:literal,
        $evidence:literal, $fallback:literal, $metric:literal $(,)?) => {
        Point {
            point: $name,
            lane: Lane::$lane,
            variants: $variants,
            subject: $unit,
            consumer: $consumer,
            evidence: $evidence,
            fallback: $fallback,
            metric: $metric,
        }
    };
}

#[cfg(test)]
mod tests;

pub const POINTS: &[Point] = &[
    point!(
        "lesson_supply",
        Waited,
        &["lesson_selection_v1", "lesson_step_v1", "lesson_supply_v5"],
        "Prompt request × lesson revision × exposure opportunity",
        "Prompt assembly and delivery",
        "What the session did after the lesson reached it, and whether that worked",
        "Keep mandatory guidance and choose other lessons by relevance",
        "Lessons that helped, per 100 prompts"
    ),
    point!(
        "supply_verdict",
        Background,
        &["supply_verdict_program_v2", "supply_verdict_v6"],
        "Supplied item ID × observation window × axis",
        "Lesson ranking, outcome history and retirement",
        "A tool call after the lesson arrived that follows it or goes against it",
        "The outcome stays unknown",
        "Lessons retired by mistake"
    ),
    point!(
        "turn_judge",
        Background,
        &[
            "turn_judge_legacy_v1",
            "turn_judge_program_v3",
            "turn_judge_stop_program_v1",
            "turn_judge_stop_v1",
            "turn_judge_v5"
        ],
        "Operator turn × stop request × axis",
        "Turn history, corrections and unmet asks",
        "Evidence of what the turn delivered or a reply that assesses it",
        "Checked facts are kept and the reaction stays unknown",
        "False claims of completion and missed corrections"
    ),
    point!(
        "correction_classifier",
        Soon,
        &[
            "correction_classifier_interjection_v3",
            "correction_classifier_v3",
            "correction_link_v1"
        ],
        "Incoming message × referenced turn × stage",
        "Ask ledger and stage correction proposals",
        "A person saying which earlier turn a message corrects",
        "The message is kept for review",
        "Corrections missed, or tied to the wrong turn"
    ),
    point!(
        "label_prelabel",
        Background,
        &["label_prelabel_v2"],
        "Turn ID × review batch × axis",
        "Evaluation queue",
        "Your own label of the turn, given without seeing mike's guess",
        "The turn is shown without a suggestion",
        "Mistakes found per turn reviewed"
    ),
    point!(
        "session_judge",
        Background,
        &["session_judge_v3"],
        "Session × task scope × ending revision",
        "Session review and retrieval",
        "The work of the session accepted, or taken up again because it was not finished",
        "The work stays open",
        "Unfinished sessions called finished"
    ),
    point!(
        "change_author",
        Background,
        &["change_author_v6"],
        "Change event × worktree × path or ref",
        "Change attribution and finding routing",
        "A commit or tool call by one session that contains the same change",
        "The author stays unknown",
        "Changes given to the wrong session"
    ),
    point!(
        "mail_reply_link",
        Waited,
        &["mail_reply_link_v1"],
        "Reply message × parent candidate set",
        "Mail threading and follow-up",
        "A reply that names the message it answers",
        "The reply is linked only when it names a message itself",
        "Replies linked to the wrong message, and links missed"
    ),
    point!(
        "skill_trigger",
        Background,
        &["skill_trigger_v2"],
        "Draft skill revision × evaluation message × catalogue",
        "Draft skill evaluation",
        "An explicit request or rejection and evidence of which skill the session used",
        "The draft waits for review",
        "Missed and unnecessary skill loads"
    ),
    point!(
        "probe_session",
        Background,
        &["probe_session_v3"],
        "Session opening × classification time",
        "Inclusion in analysis",
        "A session known to be a test, or known to have done real work",
        "The session is kept as real work",
        "Real work thrown out as a test"
    ),
    point!(
        "prod_detect",
        Background,
        &["prod_detect_v2"],
        "Prompt × outstanding ask",
        "Correction filtering",
        "A next message that plainly carries on with the work or corrects it",
        "The message is treated as a possible correction",
        "Corrections taken for a nudge"
    ),
    point!(
        "directive",
        Background,
        &["directive_v3"],
        "Instruction span × action × affected resource",
        "Dossier and permission checks",
        "Your own words that allow or forbid the action, with what they cover and for how long",
        "Nothing more is allowed than before",
        "Permissions read into a message that gave none"
    ),
    point!(
        "diagnostic_phrase",
        Background,
        &["diagnostic_phrase_v4"],
        "Request × phrase span × detector revision",
        "Diagnostic finding and reminder",
        "A review of the exact words, with the text around them",
        "The finding stays as it was",
        "Reminders sent for nothing, and excuses missed"
    ),
    point!(
        "blocked_dialog",
        Waited,
        &["blocked_dialog_v1"],
        "Terminal × prompt instance × runtime version",
        "Launcher status",
        "The dialog's name from Claude Code itself",
        "mike reports an unknown dialog and does nothing",
        "Dialogs given the wrong name"
    ),
    point!(
        "log_group",
        Background,
        &["log_group_template_v1"],
        "Two log event IDs × component version",
        "Wright incident grouping",
        "A shared cause found for both lines, or two causes",
        "Keep the incidents separate",
        "Different problems joined into one"
    ),
    point!(
        "weasel_after",
        Background,
        &["weasel_after_v1"],
        "Stream × intercepted span × rule revision",
        "Interception review",
        "A review of the words that were cut and of the final reply",
        "The setting for cutting replies stays as it is",
        "Replies cut for nothing, per 1,000"
    ),
    point!(
        "thread_pick",
        Waited,
        &["thread_pick_v3"],
        "Request × candidate thread revisions",
        "Keeper card delivery",
        "A message that names the thread, or a switch to another thread right after",
        "No thread is offered",
        "Wrong threads offered, and the right one missed"
    ),
    point!(
        "thread_status",
        Background,
        &["thread_status_v1"],
        "Thread × checkpoint revision",
        "Status suggestion",
        "The thread closed by its owner, or more work on it",
        "The status stays as it is",
        "Threads called finished too early"
    ),
    point!(
        "recall_topic",
        Waited,
        &["recall_topic_v2"],
        "Recall request × typed topic × catalogue",
        "Recall injection",
        "A second try that found the topic that was meant",
        "The search goes ahead with the words as typed",
        "Lessons from the wrong topic"
    ),
    point!(
        "lesson_shape",
        Background,
        &["lesson_shape_v1"],
        "Proposal revision × rule",
        "Proposal rewrite or retention",
        "A review that kept, reworded or refused this version of the lesson",
        "The proposal is kept",
        "Useful rules lost"
    ),
    point!(
        "lesson_audience",
        Background,
        &["lesson_audience_v1"],
        "Lesson revision × audience",
        "Lesson eligibility",
        "A review that says who the lesson is for",
        "The lesson keeps the audience it has",
        "Lessons sent to sessions they are not for"
    ),
    point!(
        "topic_assign",
        Background,
        &["topic_assign_v2"],
        "Proposed lesson × topic catalogue",
        "Topic filing",
        "The topic its author gave, or a later move to another topic",
        "The lesson waits without a topic",
        "Lessons moved again later"
    ),
    point!(
        "topic_merge",
        Background,
        &["topic_merge_v3"],
        "Topic pair × membership revisions",
        "Topic consolidation",
        "A review that merged the two topics, kept them apart or undid a merge",
        "Both topics stay",
        "Merges that had to be undone"
    ),
    point!(
        "lesson_relation",
        Background,
        &["lesson_relation_v3"],
        "Ordered pair of lesson revisions × relation or citation",
        "Lesson graph",
        "A review of how the two lessons relate",
        "No relation is stored",
        "Contradictions missed"
    ),
    point!(
        "lesson_relate",
        Background,
        &["lesson_relate_v1", "lesson_relate_placement_v2"],
        "Proposed revision × neighbour or destination",
        "Write-time reconciliation and placement",
        "A review of what was done with the new lesson",
        "The proposal is kept, so nothing is lost",
        "Rules lost when lessons were joined"
    ),
    point!(
        "proposal_order",
        Background,
        &["proposal_order_v1"],
        "Review impression × proposal revision",
        "Review queue",
        "Which proposals were seen, and what was decided about each",
        "The oldest proposal comes first",
        "Good proposals on the first page"
    ),
    point!(
        "search_grade",
        Background,
        &["search_grade_v1"],
        "Search request × result revision × position",
        "Search tuning",
        "A result that the session went on to use, or plainly could not use",
        "The search keeps its order",
        "Used results among the first five"
    ),
    point!(
        "semantic_tag",
        Background,
        &["semantic_tag_v2"],
        "Correction event × anchor set",
        "Pattern index",
        "A review of the kind of mistake, or that there is none",
        "The correction stays without a kind",
        "Corrections filed under the wrong kind"
    ),
    point!(
        "repeats_group",
        Background,
        &["repeats_group_v2"],
        "Two ask IDs × clustering policy",
        "Recurring request groups",
        "A message that says it repeats an earlier one, or two that wanted different things",
        "The two stay apart",
        "Different requests counted as one"
    ),
    point!(
        "project_merge",
        Waited,
        &["project_merge_v1"],
        "Project pair × repository lineage",
        "Project reconciliation",
        "A review that says whether the two folders are one project",
        "The projects stay apart",
        "Projects joined by mistake"
    ),
    point!(
        "fleet_stop_check",
        Waited,
        &["fleet_stop_check_v2"],
        "Run × seat × task generation × stop",
        "Stop or push-back",
        "Whether anything was still open when the session stopped",
        "Required checks still hold the session back",
        "Sessions that stopped too early, or were held for nothing"
    ),
    point!(
        "fleet_wake_check",
        Waited,
        &["fleet_wake_check_v2"],
        "Recipient seat × message × pending dependency",
        "Wake scheduling",
        "What the receiver did with the message, or what waited because it slept",
        "Required messages are always delivered",
        "Messages that woke nobody in time"
    ),
    point!(
        "fleet_triage",
        Soon,
        &["fleet_triage_v3"],
        "Check receipt × command × tree",
        "Retry and repair routing",
        "The same check run again, knowing what changed in between",
        "The number of tries stays limited",
        "Tries wasted before the check passed"
    ),
    point!(
        "fleet_commit_message",
        Waited,
        &["fleet_commit_message_v3"],
        "Commit SHA × message revision × warning axis",
        "Post-landing warning",
        "A review of the message against the change that landed",
        "mike only warns and never blocks",
        "Warnings for a good message, and gaps missed"
    ),
    point!(
        "fleet_effort",
        Background,
        &["fleet_effort_v4"],
        "Run × seat × step × request span",
        "Token allocation report",
        "Which steps were work, coordination or waiting, from what they did",
        "The step is shown as not sorted",
        "How far the shares are from the real ones"
    ),
    point!(
        "gate_blame",
        Soon,
        &["gate_blame_v2"],
        "Gate failure × regression range × candidate commit",
        "Suspect attribution",
        "The first commit at which the check fails, or the repair that made it pass",
        "No commit is named",
        "Wrong commit named"
    ),
    point!(
        "leaf_judge",
        Soon,
        &["leaf_judge_v7"],
        "Task × revision × criterion × clause",
        "Acceptance gate",
        "For each criterion, a check that proves it or shows it is not met",
        "The criterion waits for proof",
        "Criteria passed without being met"
    ),
    point!(
        "problem_solver",
        Soon,
        &["problem_solver_v2"],
        "Incident × intervention × attempt",
        "Coordinator remedy",
        "What was tried, and whether the problem stayed away",
        "The problem goes to the coordinator",
        "Problems that came back"
    ),
    point!(
        "needs_operator",
        Waited,
        &["needs_operator_v2"],
        "Escalation ID × routing hop",
        "Operator inbox",
        "Who answered the question in the end, and whether they were allowed to",
        "The question goes to you",
        "Questions that should have reached you, and ones that need not have"
    ),
    point!(
        "code_finding_keep",
        Waited,
        &["code_finding_keep_v2"],
        "Finding × file revision × exception",
        "Scan disposition",
        "A review of the reason, for the code as it was",
        "The finding stays open",
        "Bad reasons let through, and good ones refused"
    ),
    point!(
        "docs_agent",
        Background,
        &["docs_agent_v1"],
        "Invocation × base and head × category",
        "Documentation analysis script",
        "Which documents became inaccurate after the change",
        "The fixed rules for documents still apply",
        "Documents left out of date"
    ),
];
