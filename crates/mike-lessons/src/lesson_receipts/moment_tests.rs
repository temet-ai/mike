use super::{Activity, Moment, Vocabulary, moment_of};
use crate::lesson_receipts::action::Called;

fn bash(command: &str) -> Called<'_> {
    Called {
        tool: "Bash",
        command: Some(command),
    }
}

#[test]
fn moment_of_two_known_choices_looks_for_both() {
    let moment = moment_of(
        "Before merging or deploying, read the log.",
        &[],
        &Vocabulary::default(),
    );
    assert_eq!(
        moment,
        Some(Moment::Activity {
            any_of: vec![Activity::Deploy, Activity::Merge],
            exact: true
        })
    );
}

#[test]
fn moment_of_verbs_that_share_an_object_is_that_object() {
    let moment = moment_of(
        "Before opening or closing a pull request, fetch.",
        &[],
        &Vocabulary::default(),
    );
    assert!(
        matches!(moment, Some(Moment::Activity { any_of, .. }) if any_of == [Activity::PullRequest])
    );
}

#[test]
fn came_with_a_real_push_is_true_only_for_a_clause_about_any_push() {
    let any = moment_of(
        "Before pushing your branch, fetch.",
        &[],
        &Vocabulary::default(),
    );
    let some = moment_of(
        "Before pushing Rust changes, fetch.",
        &[],
        &Vocabulary::default(),
    );
    let push = bash("cd /w && git -C /w/a push -q origin main");
    assert!(any.as_ref().is_some_and(|moment| moment.came_with(&push)));
    assert!(any.is_some_and(|moment| !moment.came_with(&bash("rg 'git push' docs"))));
    assert!(some.is_some_and(|moment| !moment.came_with(&push) && moment.needles().is_empty()));
}

#[test]
fn moment_of_a_repository_needs_its_whole_name() {
    let names = Vocabulary {
        repositories: vec!["ask-kit".to_owned()],
        ..Vocabulary::default()
    };
    assert_eq!(
        moment_of("In ask-kit-git, use one tool.", &[], &names),
        None
    );
    assert_eq!(
        moment_of("ask-kit's journal is local.", &[], &names),
        Some(Moment::Repository("ask-kit".to_owned()))
    );
}
