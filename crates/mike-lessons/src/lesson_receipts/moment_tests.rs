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
            commands: Vec::new(),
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

fn read(sentence: &str) -> Option<Moment> {
    moment_of(sentence, &[], &Vocabulary::default())
}

fn activity(any_of: &[Activity], exact: bool) -> Option<Moment> {
    Some(Moment::Activity {
        any_of: any_of.to_vec(),
        commands: Vec::new(),
        exact,
    })
}

#[test]
fn moment_of_a_clause_at_the_end_is_read_like_one_at_the_start() {
    let push = activity(&[Activity::Push], true);
    assert_eq!(read("Read the diff before pushing."), push);
    assert_eq!(read("Read the diff before you push the branch"), push);
    assert_eq!(read("Read it before the operator pushes."), None);
    assert_eq!(read("Read the diff before lunch."), None);
}

#[test]
fn moment_with_another_condition_can_only_show_that_it_never_came() {
    let limited = activity(&[Activity::Push], false);
    for text in [
        "In a shared checkout, read the diff before pushing.",
        "Read the diff if it is long before pushing.",
        "Read the diff before pushing Rust changes.",
    ] {
        assert_eq!(read(text), limited, "{text}");
    }
    assert_eq!(
        read("When a plan is unclear, ask before pushing."),
        None,
        "its own first condition cannot be seen"
    );
}

#[test]
fn came_with_a_commit_a_review_and_a_new_issue_needs_that_very_command() {
    let cases = [
        (
            "Before committing, format.",
            "git commit -m x",
            "git show commit",
        ),
        ("After a commit, fetch.", "git commit --amend", "git push"),
        (
            "Before reviewing a pull request, fetch.",
            "gh pr review 7 --approve",
            "gh pr create --fill",
        ),
        (
            "Before filing an issue, search.",
            "gh issue create -t x",
            "gh issue list",
        ),
    ];
    for (text, is_it, is_not) in cases {
        let moment = read(text);
        let came = |command| {
            moment
                .as_ref()
                .is_some_and(|moment| moment.came_with(&bash(command)))
        };
        assert!(came(is_it), "{text}: {is_it}");
        assert!(!came(is_not), "{text}: {is_not}");
    }
}

#[test]
fn moment_of_a_push_of_a_commit_is_the_push() {
    let push = activity(&[Activity::Push], true);
    assert_eq!(read("Before pushing a commit, fetch."), push);
}

fn came(text: &str, command: &str) -> bool {
    read(text).is_some_and(|moment| moment.came_with(&bash(command)))
}

#[test]
fn came_with_a_command_that_does_not_do_it_is_false() {
    let cases: [(&str, &[&str]); 7] = [
        (
            "Before pushing, fetch.",
            &[
                "git push --help",
                "git push --dry-run origin main",
                "git push -n",
                "git push origin --delete old",
                "git push -d origin old",
                "git push origin :old",
                "git stash push",
                "git log --grep push",
            ],
        ),
        (
            "Before deploying, fetch.",
            &[
                "check-deploy-status",
                "undeploy",
                "scripts/test-deploy-build",
                "scripts/lib/deploy-runs.sh",
                "deploy-status",
                "deploy-release-build",
                "deploy_run_end",
                "scripts/deploy --help",
                "scripts/deploy --dry-run",
                "scripts/deploy-proxy.sh --status",
                "cat scripts/deploy",
            ],
        ),
        (
            "Before committing, format.",
            &[
                "git commit --dry-run",
                "git commit --short",
                "git commit -h",
            ],
        ),
        (
            "Before merging, fetch.",
            &[
                "git merge --abort",
                "git merge --no-commit topic",
                "git merge-base main topic",
                "gh pr merge 7 --disable-auto",
                "gh pr merge --help",
            ],
        ),
        (
            "Before rebasing, fetch.",
            &[
                "git rebase --abort",
                "git rebase --continue",
                "git rebase -h",
            ],
        ),
        (
            "Before opening a pull request, fetch.",
            &[
                "gh pr create --help",
                "gh pr create --dry-run",
                "gh pr create --web",
                "gh pr comment 7 -b x",
                "gh pr view 7",
            ],
        ),
        (
            "Before filing an issue, search.",
            &[
                "gh issue create --help",
                "gh issue create --web",
                "gh issue close 7",
            ],
        ),
    ];
    for (text, commands) in cases {
        for command in commands {
            assert!(!came(text, command), "{text}: {command}");
        }
    }
}

#[test]
fn came_with_the_command_itself_is_true_whatever_else_it_is_given() {
    for (text, command) in [
        ("Before pushing, fetch.", "git push -u origin topic"),
        ("Before pushing, fetch.", "git push --force-with-lease"),
        (
            "Before deploying, fetch.",
            "./scripts/deploy-proxy.sh --release",
        ),
        ("Before deploying, fetch.", "scripts/deploy-everywhere 1a2b"),
        ("Before deploying, fetch.", "scripts/start-proxy.sh"),
        (
            "Before committing, format.",
            "git commit -n -m 'add --help'",
        ),
        ("Before merging, fetch.", "gh pr merge 7 --squash"),
        ("Before merging, fetch.", "git merge origin/main"),
        ("Before rebasing, fetch.", "git rebase origin/main"),
        (
            "Before opening a pull request, fetch.",
            "gh pr create --fill",
        ),
    ] {
        assert!(came(text, command), "{text}: {command}");
    }
}

#[test]
fn a_fleet_commit_is_a_commit_and_its_push_can_fail() {
    let fleet_commit = Called {
        tool: "mcp__mike__fleet_commit",
        command: None,
    };
    let came = |text| read(text).is_some_and(|moment: Moment| moment.came_with(&fleet_commit));
    assert!(came("Before committing, format."));
    assert!(!came("Before pushing, fetch."));
}

#[test]
fn moment_of_a_request_made_ready_is_not_one_that_is_opened() {
    let ready = read("Before marking a pull request ready, fetch.");
    assert!(ready.is_some_and(|moment| !moment.is_exact()));
}

fn with_spans(sentence: &str, spans: &[&str]) -> Option<Moment> {
    let spans: Vec<String> = spans.iter().map(|span| (*span).to_owned()).collect();
    moment_of(sentence, &spans, &Vocabulary::default())
}

fn is_met_by(moment: Option<&Moment>, command: &str) -> bool {
    moment.is_some_and(|moment| moment.came_with(&bash(command)))
}

#[test]
fn came_with_the_one_command_a_clause_names_is_true_only_for_a_real_run_of_it() {
    let alone = with_spans("Before running §0§, fetch.", &["harbour berth ready"]);
    let either = with_spans(
        "Before opening a pull request or running §0§, fetch.",
        &["harbour berth ready"],
    );
    for moment in [alone.as_ref(), either.as_ref()] {
        assert!(moment.is_some_and(Moment::is_exact));
        assert!(is_met_by(moment, "cd /w && ~/bin/harbour berth ready 7"));
        assert!(!is_met_by(moment, "harbour berth ready --help"));
        assert!(!is_met_by(moment, "harbour berth list"));
        assert!(!is_met_by(moment, "rg 'harbour berth ready' docs"));
    }
    assert!(is_met_by(either.as_ref(), "gh pr create --fill"));
    assert!(!is_met_by(alone.as_ref(), "gh pr create --fill"));
}

#[test]
fn seen_by_a_command_needs_its_words_in_their_order_and_asks_for_its_calls() {
    let moment = with_spans("Before running §0§, fetch.", &["~/bin/harbour berth ready"]);
    assert_eq!(
        moment.as_ref().map(Moment::seen_by).as_deref(),
        Some("harbour.*berth.*ready")
    );
    assert_eq!(
        moment.as_ref().map(Moment::needles),
        Some(vec!["bin/harbour"])
    );
}

#[test]
fn moment_of_a_command_with_more_said_about_it_or_of_an_everyday_one_is_none() {
    for (text, span) in [
        (
            "Before running §0§ on the old quay, fetch.",
            "harbour berth ready",
        ),
        ("Before the first §0§, fetch.", "harbour berth ready"),
        ("Before running §0§, fetch.", "git status"),
        (
            "Before running §0§ or tidying up the quay, fetch.",
            "harbour berth ready",
        ),
    ] {
        assert_eq!(with_spans(text, &[span]), None, "{text}");
    }
}
