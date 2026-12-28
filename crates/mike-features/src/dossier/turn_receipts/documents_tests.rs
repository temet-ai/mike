use crate::dossier::turn_receipts::steps::steps;

fn run_by(command: &str) -> Vec<String> {
    let steps = steps(command).unwrap_or_default();
    let run = steps.iter().flat_map(|step| {
        let within = step.all_within();
        std::iter::once(step).chain(within)
    });
    run.map(|step| step.words.join(" ")).collect()
}

#[test]
fn a_document_ends_only_at_its_exact_marker() {
    for (command, run) in [
        ("cat <<'END'\n  END\ncargo test\nEND\nls", vec!["cat", "ls"]),
        ("cat <<END\nEND \ncargo test\nEND\nls", vec!["cat", "ls"]),
        (
            "cat <<-END\n  END\ncargo test\n\t\tEND\nls",
            vec!["cat", "ls"],
        ),
    ] {
        assert_eq!(run_by(command), run, "{command}");
    }
    assert_eq!(steps("cat <<END\ngit push\n\tEND"), None);
}

#[test]
fn a_marker_written_inside_quotes_opens_no_document() {
    for (command, run) in [
        (
            "echo \"script <<'EOF'\n$(git push)\nEOF\n\"",
            vec!["echo _", "git push"],
        ),
        (
            "echo \"<<EOF\n$(git push)\nEOF\n\"",
            vec!["echo _", "git push"],
        ),
        (
            "echo 'x <<EOF\n'; git push\necho 'EOF'",
            vec!["echo _", "git push", "echo _"],
        ),
        (
            "ls # <<EOF\ngit push\nls\n#EOF",
            vec!["ls", "git push", "ls"],
        ),
    ] {
        assert_eq!(run_by(command), run, "{command}");
    }
}

#[test]
fn a_document_opened_by_a_command_inside_quotes_is_one() {
    let command = "git commit -m \"$(cat <<'EOF'\nit's $(git push) \"now\"\nEOF\n)\" && ls";
    assert_eq!(run_by(command), vec!["git commit -m _", "cat", "ls"]);
    let command = "x=\"`cat <<'EOF'\n$(git push)\nEOF\n`\"; ls";
    assert_eq!(run_by(command), vec!["", "cat", "ls"]);
}

#[test]
fn a_document_with_an_unusual_end_is_left_unread() {
    for opens in ["<<'END-1'", "<<\"$end\"", "<<-${end}"] {
        let command = format!("cat {opens}\nx\nEND-1");
        assert!(run_by(&command).contains(&"$(".to_owned()), "{command}");
    }
    for command in [
        "cat <<EOF\nx\nEOF",
        "cat <<< \"$x\"",
        "grep '<<<<<<< HEAD' x",
        "echo \"<<'END-1'\"",
        "echo $((1 << 4))",
        "wc -l < x",
    ] {
        assert!(!run_by(command).contains(&"$(".to_owned()), "{command}");
    }
}
