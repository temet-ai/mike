use chrono::{DateTime, Duration, Utc};

use super::{by_owner, could_name, from_named_calls, owns};
use crate::change_record::ShellRun;
use crate::change_record::placed::Placed;
use crate::change_record::watch::Git;
use crate::change_record::watch::author::{Authorship, FileChange, Window, of_file_change};
use crate::launch::fleet::decisions::test_support::DecisionsFixture;
use crate::launch::fleet::{FleetDefinition, definition::TaskDefinition};
use crate::store::persistence::change_record::NamedShellCall;

fn at(second: i64) -> DateTime<Utc> {
    DateTime::<Utc>::UNIX_EPOCH + Duration::seconds(second)
}

fn call(session: i64, tool_use_id: i64, started: i64) -> NamedShellCall {
    NamedShellCall {
        session_id: session,
        tool_use_id,
        started: at(started),
        finished: Some(at(started + 1)),
    }
}

#[test]
fn the_seat_whose_bash_call_names_the_path_is_credited_over_the_running_window() {
    assert_eq!(
        from_named_calls(&[call(1, 691_473, 10)]),
        Some(Authorship::Shell {
            session: 1,
            named_by: Some(691_473),
        })
    );
    assert_eq!(
        from_named_calls(&[call(1, 5, 10), call(1, 9, 20)]),
        Some(Authorship::Shell {
            session: 1,
            named_by: Some(9),
        })
    );
    assert_eq!(from_named_calls(&[call(1, 5, 10), call(4, 6, 10)]), None);
    assert_eq!(from_named_calls(&[]), None);
}

#[test]
fn a_window_only_shell_attribution_is_marked_inferred() {
    let inferred = Authorship::Shell {
        session: 4,
        named_by: None,
    };
    assert_eq!(inferred.detail()["inferred"], serde_json::json!(true));
    let named = Authorship::Shell {
        session: 1,
        named_by: Some(691_473),
    };
    assert_eq!(
        named.detail()["named_by_tool_use_id"],
        serde_json::json!(691_473)
    );
    assert!(named.detail().get("inferred").is_none());
}

#[test]
fn the_task_that_owns_the_path_ranks_its_seat_first() {
    let mut def = FleetDefinition::default();
    for (id, file) in [
        ("T1", "crates/mike/tests/integration/fleet_run_record.rs"),
        ("T4", "crates/mike/src/launch/fleet/operation_admission.rs"),
    ] {
        def.tasks.insert(
            id.into(),
            TaskDefinition {
                files: vec![file.into()],
                ..TaskDefinition::default()
            },
        );
    }
    let path = "crates/mike/tests/integration/fleet_run_record.rs";
    assert!(owns(&def, Some("T1"), path));
    assert!(!owns(&def, Some("T4"), path));
    assert!(!owns(&def, None, path));
    assert_eq!(by_owner(&[(10, true), (40, false)]), Some(10));
    assert_eq!(by_owner(&[(10, true), (40, true)]), None);
    assert_eq!(by_owner(&[(10, false)]), None);
}

#[test]
fn the_named_shell_lookup_reads_nothing_when_no_shell_command_ran_in_the_checkout() {
    assert!(!could_name(&[]));
    let run = ShellRun {
        session_id: 1,
        tool_use_id: 10,
        started: at(10),
        finished: Some(at(11)),
        names_checkout: false,
        command: Some("cargo fmt".to_string()),
        cwd: None,
    };
    assert!(could_name(&[run]));
}

#[tokio::test]
async fn a_file_is_given_to_the_seat_that_owns_it_on_the_first_look_only() -> anyhow::Result<()> {
    let Some(fx) = DecisionsFixture::boot(serde_json::json!({})).await? else {
        return Ok(());
    };
    let mut runs = Vec::new();
    for seat in [fx.worker, fx.peer] {
        let known = fx.handle.session_identity_by_uuid(seat).await?;
        let session_id = known.map(|identity| identity.id).unwrap_or_default();
        runs.push(ShellRun {
            session_id,
            tool_use_id: session_id,
            started: at(10),
            finished: Some(at(11)),
            names_checkout: false,
            command: None,
            cwd: None,
        });
    }
    let window = Window {
        from: at(9),
        to: at(11),
    };
    let (now, later) = (Placed::default(), Placed::read_later(None));
    let mut change = FileChange {
        absolute_path: "/tmp/decisions-test/src/parser/a.rs",
        relative_path: "src/parser/a.rs",
        before_sha: None,
        after_sha: None,
        edit: window,
        shell: window,
        placed: &now,
        owner_then: None,
    };
    let git = Git::new("/tmp/decisions-test");
    let (who, _) = of_file_change(&fx.handle, &git, &change, &runs).await?;
    assert_eq!(who.session(), runs.first().map(|run| run.session_id));
    change.placed = &later;
    let (who, _) = of_file_change(&fx.handle, &git, &change, &runs).await?;
    assert_eq!(who.session(), None, "the owner may have changed since");
    change.owner_then = runs.first().map(|run| run.session_id);
    let (who, _) = of_file_change(&fx.handle, &git, &change, &runs).await?;
    assert_eq!(who.session(), change.owner_then, "the owner of that time");
    fx.finish().await
}
