use chrono::Utc;

use super::*;

const AFTER: &str = "let first_new_line = 1;\nlet second_new_line = 2;\n";
const FILE: &str = "/w/src/a/mod.rs";

fn writes(command: &str) -> bool {
    writes_every_line(command, FILE, None, AFTER)
}

#[test]
fn text_sent_into_the_file_is_a_write_of_it() {
    for head in [
        "cat > /w/src/a/mod.rs <<'EOF'",
        "cd /w && cat > src/a/mod.rs <<'EOF'",
        "cd /w/src\ntee -a \"a/mod.rs\" >/dev/null <<EOF",
        "cat <<EOF > /w/src/a/mod.rs && cd /tmp",
    ] {
        assert!(writes(&format!("{head}\n{AFTER}EOF\nls")), "{head}");
    }
}

#[test]
fn text_that_a_script_writes_to_the_file_is_a_write_of_it() {
    let script = format!(
        "cd /w && python3 - <<'PY'\np='src/a/mod.rs'\nopen(p,'w').write('''{AFTER}''')\nPY\ncargo fmt"
    );
    assert!(writes(&script));
}

#[test]
fn a_file_of_the_same_name_elsewhere_is_not_the_file() {
    for command in [
        format!("cat > /w/src/b/mod.rs <<EOF\n{AFTER}EOF"),
        format!("cd /other && cat > src/a/mod.rs <<EOF\n{AFTER}EOF"),
        format!("cat > src/a/mod.rs <<EOF\n{AFTER}EOF"),
        format!("cat > \"$DIR/src/a/mod.rs\" <<EOF\n{AFTER}EOF"),
        format!(
            "python3 - <<PY\ns=open('{FILE}').read()\nopen('/w/src/b/mod.rs','w').write(s+'''{AFTER}''')\nPY"
        ),
    ] {
        assert!(!writes(&command), "{command}");
    }
}

#[test]
fn a_command_that_only_reads_or_quotes_the_text_writes_nothing() {
    for command in [
        format!("rg -n '{AFTER}' {FILE}"),
        format!("cat {FILE}; echo '{AFTER}'"),
        format!("cat > /tmp/b.rs <<EOF\n{AFTER}EOF\ncat {FILE}"),
        format!("python3 - <<PY\nprint(open('{FILE}').read(), '''{AFTER}''')\nPY"),
        format!("gh issue comment 5 -F - <<EOF\nopen('{FILE}','w')\n{AFTER}EOF"),
    ] {
        assert!(!writes(&command), "{command}");
    }
}

#[test]
fn a_write_of_part_of_the_text_is_not_a_write_of_all_of_it() {
    let part = format!("cat > {FILE} <<EOF\nlet first_new_line = 1;\nEOF");
    assert!(!writes(&part));
}

#[test]
fn a_whole_text_without_a_write_of_the_file_is_only_a_command_that_holds_it() {
    let run = |command: String| ShellRun {
        session_id: 7,
        tool_use_id: 70,
        started: Utc::now(),
        finished: None,
        names_checkout: false,
        command: Some(command),
        cwd: None,
    };
    let proven = |by| Authorship::Proven {
        session: 7,
        tool_use_id: 70,
        by,
    };
    let checked = |command: String| {
        let runs = [run(command)];
        whole_only_if_written(proven(Proof::WholeText), &runs, FILE, (None, AFTER))
    };
    let written = checked(format!("cat > {FILE} <<EOF\n{AFTER}EOF"));
    assert_eq!(written, proven(Proof::WholeText));
    let read = checked(format!("grep -F '{AFTER}' {FILE}"));
    assert_eq!(read, proven(Proof::CommandText));
}
