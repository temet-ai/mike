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
