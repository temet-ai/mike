use super::commands_in;

#[test]
fn commands_in_a_script_are_read_from_each_kind_of_text() {
    let script = r#"const a = await tools.exec_command({cmd:`git push origin main`});
        text((await tools.exec_command({ cmd: "echo \"done\"\nls" })).output)"#;
    assert_eq!(
        commands_in(script).as_deref(),
        Some("git push origin main\necho \"done\"\nls")
    );
}

#[test]
fn a_script_with_a_command_that_cannot_be_read_is_unknown() {
    for script in [
        "await tools.exec_command({cmd: built})",
        "await tools.exec_command({cmd:`ls`}); await tools.exec_command({cmd: built})",
        "await tools.exec_command({cmd:`git push ${branch}`})",
        "store('x', 1)",
    ] {
        assert_eq!(commands_in(script), None, "{script}");
    }
}
