use serde_json::json;

use super::*;

const FILE: &str = "/w/src/a.rs";
const AFTER: &str = "let first_new_line = 1;\nlet second_new_line = 2;\n";
const CITED: Wrote = Wrote {
    session: 7,
    tool_use_id: 70,
};

fn at(seconds: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::seconds(seconds)
}

fn run(session: i64, tool_use_id: i64, command: &str) -> ShellRun {
    ShellRun {
        session_id: session,
        tool_use_id,
        started: at(99),
        finished: Some(at(101)),
        names_checkout: false,
        command: Some(command.to_owned()),
        cwd: None,
    }
}

fn write() -> ShellRun {
    run(7, 70, &format!("cat > {FILE} <<'EOF'\n{AFTER}EOF"))
}

fn edit(session: i64, tool_use_id: i64, text: &str) -> EditCall {
    EditCall {
        session_id: session,
        tool_use_id,
        tool_name: "Write".to_owned(),
        at: at(99),
        ran_from: at(99),
        ran_to: Some(at(101)),
        failed: Some(false),
        input: Some(json!({ "content": text })),
    }
}

fn seen<'a>(runs: &'a [ShellRun], calls: &'a [EditCall]) -> Seen<'a> {
    Seen {
        author: None,
        texts: Some((None, AFTER)),
        runs,
        calls,
        file: FILE,
        at: at(100),
    }
}

#[test]
fn a_proof_that_names_another_session_refutes_and_one_that_names_the_same_does_not() {
    let by = |author| Seen {
        author: Some(author),
        ..seen(&[], &[])
    };
    assert!(by(8).refutes(CITED));
    assert!(!by(7).refutes(CITED));
}

#[test]
fn what_cannot_be_read_or_is_no_longer_there_refutes_nothing() {
    assert!(!seen(&[], &[]).refutes(CITED), "the cited call is gone");
    let wrong = [run(7, 70, "ls")];
    let unreadable = Seen {
        texts: None,
        ..seen(&wrong, &[])
    };
    assert!(!unreadable.refutes(CITED), "the file cannot be read");
    let silent = [ShellRun {
        command: None,
        ..write()
    }];
    assert!(!seen(&silent, &[]).refutes(CITED), "the command is gone");
    let empty = [EditCall {
        input: None,
        ..edit(7, 70, AFTER)
    }];
    assert!(!seen(&[], &empty).refutes(CITED), "the edit is gone");
}

#[test]
fn a_cited_write_that_still_fits_is_not_refuted_for_want_of_a_proof() {
    assert!(!seen(&[write(), run(3, 30, "cargo test")], &[]).refutes(CITED));
    assert!(!seen(&[], &[edit(7, 70, AFTER)]).refutes(CITED));
}

#[test]
fn a_cited_write_that_does_not_fit_or_is_shared_is_refuted() {
    let only_reads = [run(7, 70, &format!("grep -F '{AFTER}' {FILE}"))];
    assert!(seen(&only_reads, &[]).refutes(CITED));
    let shared = [write(), run(3, 30, "echo 'let second_new_line = 2;'")];
    assert!(seen(&shared, &[]).refutes(CITED));
    assert!(seen(&[], &[edit(7, 70, "another text")]).refutes(CITED));
    let both = [edit(7, 70, AFTER), edit(3, 30, AFTER)];
    assert!(seen(&[], &both).refutes(CITED));
}
