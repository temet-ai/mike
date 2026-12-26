use super::simple_commands;

fn words(command: &str) -> Vec<String> {
    simple_commands(command)
        .iter()
        .map(|words| words.join(" "))
        .collect()
}

#[test]
fn simple_commands_of_a_compound_line_lists_each_program_with_its_words() {
    assert_eq!(
        words("cd /w && FOO=1 timeout 60 scripts/lint-rust -p mike | tail -3; bash scripts/x.sh a"),
        [
            "cd /w",
            "scripts/lint-rust -p mike",
            "tail -3",
            "scripts/x.sh a"
        ]
    );
}

#[test]
fn simple_commands_in_quotes_or_a_heredoc_are_text_and_not_commands() {
    assert_eq!(
        words("rg 'git push --force' docs\ngit commit -F - <<'EOF'\ngit push --force\nEOF\nls"),
        ["rg git push --force docs", "git commit -F -", "ls"]
    );
}

#[test]
fn simple_commands_of_git_leave_out_the_folder_it_runs_in() {
    assert_eq!(
        words("git -C /w/a -c user.name=x push -q origin main; git log -c"),
        ["git push -q origin main", "git log -c"]
    );
}

#[test]
fn simple_commands_after_keywords_start_at_the_program() {
    assert_eq!(
        words("if ! git push; then sleep 1; fi"),
        ["git push", "sleep 1", "fi"]
    );
}

#[test]
fn simple_commands_leave_out_a_heredoc_marker_and_keep_what_stands_after_it() {
    assert_eq!(
        words(
            "cat <<-EOF > out.txt && make check\n\tgit push\n\tEOF\ncat <<A - <<\"B\"\none\nA\ntwo\nB\nls"
        ),
        ["cat > out.txt", "make check", "cat -", "ls"]
    );
    assert_eq!(
        words("grep x <<< word\nmake check"),
        ["grep x <<< word", "make check"],
        "a here-string has no body"
    );
}

#[test]
fn simple_commands_of_a_message_built_from_a_heredoc_end_with_it() {
    assert_eq!(
        words("git commit -m \"$(cat <<'EOF'\nit's \"done\"; git push\nEOF\n)\" && make check"),
        ["git commit -m $(cat \n)", "make check"]
    );
}
