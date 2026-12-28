use std::collections::BTreeSet;

use super::*;

fn thread(slug: &str, status: &str) -> ThreadFacts {
    ThreadFacts {
        slug: slug.to_owned(),
        title: slug.to_owned(),
        goal: String::new(),
        goal_ends_at: None,
        status: status.to_owned(),
        branch: None,
        worktree: None,
        last_session_uuid: None,
        last_checkpoint_at: chrono::DateTime::UNIX_EPOCH,
        linked_sessions: BTreeSet::new(),
        checkout_dirs: BTreeSet::new(),
    }
}

fn threads() -> Vec<ThreadFacts> {
    vec![
        thread("clean-base", "active"),
        thread("ui", "implementing"),
        thread("fleet-runs", "active"),
    ]
}

#[test]
fn the_one_open_thread_a_message_names_is_that_thread() {
    let (open, closed) = (threads(), vec!["memory-keeper".to_owned()]);
    for (message, slug) in [
        ("Read clean-base first and apply it", "clean-base"),
        ("checkpoint the thread `ui` at every decision", "ui"),
        ("work_thread_get slug: fleet-runs", "fleet-runs"),
        ("put it on the UI thread", "ui"),
        ("read artifacts/threads/clean-base/worklog.md", "clean-base"),
        ("read threads/ui/worklog.md", "ui"),
        ("merge feat/clean-base today", "clean-base"),
        ("merge origin/docs/clean-base today", "clean-base"),
        (
            "see http://localhost:9990/threads?project=x&thread=clean-base",
            "clean-base",
        ),
        ("see http://localhost:9990/threads?thread=ui#top", "ui"),
    ] {
        assert_eq!(
            named(message, &open, &closed),
            Named::Open(slug),
            "{message}"
        );
    }
}

#[test]
fn a_common_word_or_part_of_a_longer_name_names_no_thread() {
    let open = threads();
    for message in [
        "rebuild the ui from the components",
        "coordinate with session clean-base-milestone",
        "compare clean-base with fleet-runs",
        "open notes/clean-base.json",
        "open the thread ui.svelte",
        "carry on",
    ] {
        assert_eq!(named(message, &open, &[]), Named::Unclear, "{message}");
    }
}

#[test]
fn a_closed_thread_counts_only_when_the_message_calls_it_a_thread() {
    let (open, closed) = (threads(), vec!["memory-keeper".to_owned()]);
    assert_eq!(
        named(
            "add a finding on the memory-keeper work thread",
            &open,
            &closed
        ),
        Named::Closed("memory-keeper")
    );
    assert_eq!(
        named("the memory-keeper stage is slow", &open, &closed),
        Named::Unclear
    );
    assert_eq!(
        named(
            "move the thread memory-keeper into clean-base",
            &open,
            &closed
        ),
        Named::Open("clean-base")
    );
}

#[test]
fn a_listed_thread_that_is_not_open_is_not_picked_by_name() {
    let listed = vec![thread("old-plan", "done")];
    assert_eq!(named("read old-plan", &listed, &[]), Named::Unclear);
}
