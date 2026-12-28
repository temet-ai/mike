use super::{Join, steps};

fn read(command: &str) -> Vec<(String, Option<Join>)> {
    steps(command)
        .unwrap_or_default()
        .into_iter()
        .map(|step| (step.words.join(" "), step.join))
        .collect()
}

fn programs(command: &str) -> Vec<String> {
    read(command).into_iter().map(|(words, _)| words).collect()
}

#[test]
fn steps_of_a_chain_keep_their_words_and_what_joins_them() {
    assert_eq!(
        read("cd /x && cargo test 2>&1 | tail -3; git push"),
        vec![
            ("cd /x".to_owned(), Some(Join::And)),
            ("cargo test 2>&1".to_owned(), Some(Join::Pipe)),
            ("tail -3".to_owned(), Some(Join::Then)),
            ("git push".to_owned(), None),
        ]
    );
}

#[test]
fn steps_leave_out_what_stands_in_quotes_and_heredocs() {
    let command =
        "git commit -F - <<'EOF'\nthen run cargo test && git push\nEOF\necho \"git push\"";
    assert_eq!(programs(command), vec!["git commit -F -", "echo _"]);
}

#[test]
fn steps_see_past_wrappers_assignments_and_comments() {
    assert_eq!(
        programs("RUST_LOG=debug timeout -k 5 600 cargo test # git push"),
        vec!["cargo test"]
    );
    assert_eq!(
        programs("sudo env A=1 make lint\n# git push\nSHA=$(git rev-parse HEAD)"),
        vec!["make lint", "git rev-parse HEAD"]
    );
}

#[test]
fn steps_join_a_line_that_goes_on() {
    assert_eq!(
        programs("git push \\\n  origin main"),
        vec!["git push origin main"]
    );
}

#[test]
fn steps_of_a_command_with_an_open_quote_or_heredoc_are_unknown() {
    assert_eq!(steps("echo don't && git push"), None);
    assert_eq!(steps("cat <<EOF\ngit push"), None);
}

#[test]
fn a_job_sent_to_the_background_says_so() {
    assert_eq!(
        read("cargo test &"),
        vec![("cargo test".to_owned(), Some(Join::Background))]
    );
}

fn within(command: &str) -> Vec<(String, Vec<String>)> {
    steps(command)
        .unwrap_or_default()
        .iter()
        .map(|step| {
            let inner = step.all_within();
            let inner = inner.iter().map(|one| one.words.join(" ")).collect();
            (step.words.join(" "), inner)
        })
        .collect()
}

#[test]
fn a_step_keeps_what_runs_inside_its_quotes_and_documents() {
    for (command, outer, inner) in [
        ("echo \"$(git push) done\"", "echo _", vec!["git push"]),
        ("echo \"`git push`\"", "echo _", vec!["git push"]),
        ("cat <<EOF\n$(git push)\nEOF", "cat", vec!["git push"]),
        ("cat <<-\"EOF\"\n$(git push)\nEOF", "cat", vec![]),
        ("cat <<\\EOF\n$(git push)\nEOF", "cat", vec![]),
        ("echo '$(git push)'", "echo _", vec![]),
        (
            "git commit -m \"$(cat <<'EOF'\nrun $(git push)\nEOF\n)\"",
            "git commit -m _",
            vec!["cat"],
        ),
        (
            "echo \"$(ls \"$(cargo test | tail -1)\")\"",
            "echo _",
            vec!["ls _", "cargo test", "tail -1"],
        ),
        ("echo \"$(case $x in a) ls;; esac)\"", "echo _", vec!["$("]),
    ] {
        let inner: Vec<String> = inner.into_iter().map(str::to_owned).collect();
        assert_eq!(
            within(command),
            vec![(outer.to_owned(), inner)],
            "{command}"
        );
    }
}

#[test]
fn a_command_kept_in_a_variable_is_a_step_of_its_own() {
    assert_eq!(
        within("out=\"$(cargo test 2>&1)\"; echo \"$out\"; x=1"),
        vec![
            (String::new(), vec!["cargo test 2>&1".to_owned()]),
            ("echo _".to_owned(), vec![]),
        ]
    );
}

#[test]
fn a_quoted_option_keeps_its_name_and_never_passes_for_the_plain_one() {
    assert_eq!(
        programs("find . \"-exec\" x '--pre=./a b' \"- item\" 'x -y'"),
        vec!["find . -exec_ x --pre_ -_ _"]
    );
}

#[test]
fn an_apostrophe_in_a_comment_hides_no_command() {
    let command = "# don't wait\ngit push # it's quick\necho $# a#b";
    assert_eq!(programs(command), vec!["git push", "echo $# a#b"]);
}
