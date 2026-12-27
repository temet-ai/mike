use super::misplaced;

const REFINEMENT: &str = "In lantern, ticket refinement is done by the system alone (read, investigate with the code map, write the plan YAML, pick agents, mark ready).";
const CHANGE_REVIEW: &str =
    "When reviewing a pull request, run `scripts/compare-logs` to see changed checks.";
const PLAN_REVIEW: &str = "When reviewing a plan, name the missing step in one line.";

const REFINE: &str = "Refine lantern#33: The lamp goes out at noon. It is issue 33 of example/lantern in its tracker.\nRead the issue. Before each review round the daemon runs the test. CI runs the checks on every pull request.\nstages:\n  - name: implement";
const PLAN: &str = "Review the plan for lantern#33 (plan-review, round 1): The lamp goes out at noon. It is issue 33 of example/lantern in its tracker.\nThe plan's checks:\n1. The lamp is lit at noon.\nFor a numbered reply from another refiner, author or reviewer on this issue, ask ROLE.";
const CHANGE: &str = "Review the pull request for lantern#33: The lamp goes out at noon. It is issue 33 of example/lantern in its tracker.\nJudge the code and its tests by reading them. Its refiner, author and arbiter are the other agents of this issue.";
const WORK: &str = "Work on lantern#33: The lamp goes out at noon. It is issue 33 of example/lantern in its tracker.\nThe plan's checks, each to hold before you finish:\n1. The lamp is lit at noon.\nIts refiner, reviewer and arbiter are the other agents of this issue.";

fn all_misplaced(lessons: &[&str], prompts: &[&str]) {
    for lesson in lessons {
        for prompt in prompts {
            assert!(misplaced(lesson, prompt), "{lesson}\n--\n{prompt}");
        }
    }
}

fn none_misplaced(lessons: &[&str], prompts: &[&str]) {
    for lesson in lessons {
        for prompt in prompts {
            assert!(!misplaced(lesson, prompt), "{lesson}\n--\n{prompt}");
        }
    }
}

fn misplaced_refinement_advice_in_a_later_stage_is_true() {
    all_misplaced(
        &[
            REFINEMENT,
            "When refining a ticket, name the files it touches.",
            "In example.js, while refining an old ticket for another team, name its files. Leave the ticket's own words alone.",
            "During ticket refinement, list the open choices.",
        ],
        &[PLAN, CHANGE, WORK],
    );
}

fn misplaced_review_advice_where_there_is_nothing_to_review_is_true() {
    all_misplaced(
        &[
            CHANGE_REVIEW,
            "Whenever reviewing PRs, open the failing check first.",
        ],
        &[REFINE, PLAN],
    );
    all_misplaced(&[PLAN_REVIEW], &[CHANGE, WORK]);
}

fn misplaced_brief_from_any_launcher_reads_the_same_opening() {
    let brief = "Work on tools/lamp#7: Mend the wick.";
    let reminder = format!("<system-reminder source=\"hook\">\n{REFINEMENT}\n</system-reminder>");
    for prompt in [
        brief.to_owned(),
        format!("some-launcher: {brief}"),
        format!("<pasted_content id=\"0057\">\n{brief}\n</pasted_content id=\"0057\">"),
        format!("<task kind=\"build\"><brief>{brief}</brief></task>"),
        format!("<context>The lamp is old.</context>\n{brief}"),
        format!("{reminder}\n{brief}\n{reminder}"),
        "work on https://code.example/tools/lamp/issues/7: Mend the wick.".to_owned(),
        "Implement #7".to_owned(),
        "Review PR #7".to_owned(),
        "Review the merge request for tools/lamp!7 against its plan.".to_owned(),
    ] {
        all_misplaced(&[REFINEMENT], &[prompt.as_str()]);
    }
    all_misplaced(
        &[CHANGE_REVIEW],
        &[
            "Refine the ticket",
            "Refine the ticket for lamp#LAMP-7: Wick",
        ],
    );
}

fn misplaced_advice_for_the_assigned_or_an_overlapping_stage_is_false() {
    none_misplaced(&[REFINEMENT], &[REFINE]);
    none_misplaced(&[CHANGE_REVIEW], &[CHANGE, WORK]);
    none_misplaced(&[PLAN_REVIEW], &[PLAN, REFINE]);
}

fn misplaced_activity_requested_elsewhere_in_the_brief_is_false() {
    none_misplaced(
        &[REFINEMENT],
        &[
            "Work on lantern#33: Mend the lamp. First refine the ticket.",
            "Work on lantern#33: Mend the lamp.\nRecord the plan as your result.",
            "Work on lantern#33: Ticket refinement loses the title.",
            "Review the plan for lantern#33: Lamp. The ticket must be refined where it is unclear.",
            "Review the pull request for lantern#33: Lamp. Then clarify the issue.",
        ],
    );
    none_misplaced(
        &[CHANGE_REVIEW],
        &[
            "Refine lantern#33: Lamp. Then review the open pull request.",
            "Review the plan for lantern#33: Lamp. A code review follows in this session.",
        ],
    );
    none_misplaced(
        &[PLAN_REVIEW],
        &["Work on lantern#33: Lamp. Write a plan, then review it."],
    );
}

fn misplaced_unclear_opening_is_false() {
    none_misplaced(
        &[REFINEMENT, CHANGE_REVIEW, PLAN_REVIEW],
        &[
            "",
            "Mend the lamp.",
            "Work on the lamp page",
            "Work on lantern#33 ticket wording",
            "Review lantern#33",
            "Review the plan",
            "Review the pull request for the reader, please",
            "Refine the ticket list page",
            "Why did you work on lantern#33: was it broken?",
            "Read this first.\nWork on lantern#33: Lamp.",
            "<pasted_content>Work on lantern#33: Lamp.</pasted_content>\nwhat does this mean?",
            "<transcript>Work on lantern#33: Lamp.</transcript>",
            "<system-reminder>\nWork on lantern#33: Lamp.",
            "Work on lantern#33: Lamp.\n<system-reminder>\nnever closed",
        ],
    );
}

fn misplaced_advice_without_one_narrow_scope_is_false() {
    none_misplaced(
        &[
            "",
            "Run `scripts/check`.",
            "Name the files a ticket touches, as ticket refinement expects.",
            "Outside ticket refinement, leave the ticket's text alone.",
            "In lantern, ticket refinement is not done by the system.",
            "Ticket refinement is done, so start from its plan.",
            "Ticket refinement plans are kept in the tracker.",
            "In ticket refinement code, keep the parser pure.",
            "When refining a ticket list, keep the rows still.",
            "When refining a ticket or writing code, name the files.",
            "When refining a ticket, plan or commit, name the files.",
            "When refining a ticket, writing code, or testing, name the files.",
            "When refining a ticket, name the files. Tests run once.",
            "When refining a ticket, name the files. In a plan, name them too.",
            "When refining a ticket, name the files, as in every other stage.",
            "Before reviewing a pull request, push it.",
        ],
        &[PLAN, CHANGE, WORK, REFINE],
    );
}

fn misplaced_advice_that_also_addresses_the_assigned_stage_is_false() {
    none_misplaced(
        &["When refining a ticket, name the files its implementer may change."],
        &[WORK],
    );
    none_misplaced(
        &["When refining a ticket, name the risks; the plan reviewer weighs them."],
        &[PLAN, CHANGE],
    );
    none_misplaced(
        &["When reviewing a pull request, compare it with the ticket refinement."],
        &[REFINE],
    );
}

// Share the compiled launcher and scope patterns across related examples.
#[test]
fn clear_assignments_exclude_narrow_advice_for_another_stage() {
    misplaced_refinement_advice_in_a_later_stage_is_true();
    misplaced_review_advice_where_there_is_nothing_to_review_is_true();
    misplaced_brief_from_any_launcher_reads_the_same_opening();
}

#[test]
fn mixed_and_ambiguous_assignments_keep_the_advice() {
    misplaced_advice_for_the_assigned_or_an_overlapping_stage_is_false();
    misplaced_activity_requested_elsewhere_in_the_brief_is_false();
    misplaced_unclear_opening_is_false();
    misplaced_advice_without_one_narrow_scope_is_false();
    misplaced_advice_that_also_addresses_the_assigned_stage_is_false();
}
