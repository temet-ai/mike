use super::shell::{Segment, segments};

fn lines(command: &str) -> Vec<String> {
    segments(command).iter().map(Segment::line).collect()
}

#[test]
fn segments_split_on_operators_outside_quotes_only() {
    assert_eq!(
        lines("cd /work && rg 'a|b; c' src | head -3; echo \"x && y\""),
        ["cd /work", "rg a|b; c src", "head -3", "echo x && y"]
    );
}

#[test]
fn segments_skip_heredoc_bodies_and_comments() {
    assert_eq!(
        lines("python3 - <<'E'\nrun('cargo test')\nE\n# cargo test\nls"),
        ["python3 -", "ls"]
    );
}

#[test]
fn segments_find_the_program_behind_environment_and_limits() {
    let found = segments("TMPDIR=/t timeout -k 5 60 cargo nextest run");
    assert_eq!(found[0].program, "cargo");
    assert_eq!(found[0].assigned, [("TMPDIR".to_owned(), "/t".to_owned())]);
}

#[test]
fn segments_keep_written_files_out_of_the_line() {
    let found = segments("cargo test --lib > out.log 2>&1");
    assert_eq!(found[0].line(), "cargo test --lib");
    assert_eq!(found[0].written, ["out.log"]);
}

#[test]
fn segments_carry_the_exit_status_through_and_but_not_through_a_pipe() {
    let carries = |command: &str| segments(command)[0].exit_carries;
    assert!(carries("cargo test"));
    assert!(carries("cargo test && echo ok"));
    assert!(!carries("cargo test | tail -3"));
    assert!(!carries("cargo test; echo done"));
    assert!(!carries("cargo test || true"));
}

#[test]
fn segments_open_the_command_given_to_another_shell() {
    assert_eq!(
        lines("ssh box 'cd /work && cargo test'"),
        ["ssh box cd /work && cargo test", "cd /work", "cargo test"]
    );
}
