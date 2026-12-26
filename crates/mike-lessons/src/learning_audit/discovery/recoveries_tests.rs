use super::recoveries::{Recovery, recoveries};
use super::steps::Step;
use super::test_steps::{bash, edit, failing};

fn found(steps: &[Step]) -> Vec<Recovery> {
    recoveries(&steps.iter().collect::<Vec<_>>())
}

fn suite(request: i64, command: &str, passed: i64, failed: i64) -> Step {
    bash(
        request,
        command,
        &format!("Summary [ 1.0s] 9 tests run: {passed} passed, {failed} failed, 0 skipped"),
    )
}

#[test]
fn recoveries_join_the_failure_the_change_and_the_pass() {
    let all = found(&[
        suite(1, "cargo nextest run -p app | tail -3", 18, 2),
        edit(2),
        suite(3, "cargo nextest run -p app | tail -3", 20, 0),
    ]);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].failures, [0]);
    assert_eq!(all[0].changes, [1]);
    assert_eq!(all[0].success, 2);
    assert_eq!(all[0].hidden_failures, 1);
    assert_eq!(all[0].passed, Some(20));
}

#[test]
fn recoveries_need_a_change_between_failure_and_pass() {
    let command = "cargo nextest run -p app";
    assert!(found(&[suite(1, command, 18, 2), suite(2, command, 20, 0)]).is_empty());
}

#[test]
fn recoveries_wait_for_a_pass_as_wide_as_the_failure() {
    let steps = [
        suite(1, "cargo nextest run -p app", 18, 2),
        edit(2),
        suite(3, "cargo nextest run -p app one_test", 1, 0),
    ];
    assert!(found(&steps).is_empty());
    let mut wider = steps.to_vec();
    wider.push(suite(4, "./tools/verify", 40, 0));
    assert_eq!(found(&wider)[0].success, 3);
}

#[test]
fn recoveries_without_counts_need_the_same_command() {
    let broken = failing(bash(1, "cargo clippy -p app", "Exit code 101"));
    let other = bash(3, "cargo clippy -p docs", "Finished");
    let same = bash(4, "cargo clippy -p app", "Finished");
    assert!(found(&[broken.clone(), edit(2), other.clone()]).is_empty());
    assert_eq!(found(&[broken, edit(2), other, same])[0].success, 3);
}

#[test]
fn recoveries_keep_two_checkouts_apart() {
    let all = found(&[
        suite(1, "cd /work/one && cargo nextest run", 18, 2),
        edit(2),
        suite(3, "cd /work/two && cargo nextest run", 30, 0),
    ]);
    assert!(all.is_empty());
    let nested = found(&[
        suite(1, "cd /work/one/app && cargo nextest run", 18, 2),
        edit(2),
        suite(3, "cd /work/one && cargo nextest run", 30, 0),
    ]);
    assert_eq!(nested.len(), 1);
}

#[test]
fn recoveries_count_a_new_variable_as_the_change() {
    let steps = |second: &str| {
        [
            suite(1, "cargo nextest run", 18, 2),
            suite(2, second, 20, 0),
        ]
    };
    assert_eq!(found(&steps("TMPDIR=/s cargo nextest run"))[0].changes, [1]);
    assert!(found(&steps("RUST_BACKTRACE=1 cargo nextest run")).is_empty());
}

#[test]
fn recoveries_count_files_written_from_a_script_but_not_notes_in_a_temporary_folder() {
    let with = |command: &str| {
        found(&[
            suite(1, "cargo nextest run", 18, 2),
            bash(2, command, "ok"),
            suite(3, "cargo nextest run", 20, 0),
        ])
        .len()
    };
    assert_eq!(with("python3 - <<'E'\nopen('a.rs','w').write(s)\nE"), 1);
    assert_eq!(with("sed -i 's/a/b/' src/lib.rs"), 1);
    assert_eq!(with("cat > src/lib.rs <<'E'\nx\nE"), 1);
    assert_eq!(with("cat > /tmp/notes.md <<'E'\nx\nE"), 0);
    assert_eq!(with("sed -n 1,5p src/lib.rs"), 0);
}

#[test]
fn recoveries_keep_the_readings_of_the_failed_output() {
    let all = found(&[
        suite(
            1,
            "cargo nextest run > /t/root.log 2>&1; tail -1 /t/root.log",
            18,
            2,
        ),
        bash(2, "rg -A3 panicked /t/root.log", "path is too long"),
        edit(3),
        suite(4, "cargo nextest run", 20, 0),
    ]);
    assert_eq!(all[0].readings, [1]);
}
