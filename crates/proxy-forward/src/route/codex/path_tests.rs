use super::*;

#[test]
fn the_upstream_path_loses_the_prefix_and_mikes_own_segment() {
    for (sent, upstream_path) in [
        ("/codex/responses", "/responses"),
        ("/codex/models?client_version=1", "/models?client_version=1"),
        ("/codex/pid/42/responses", "/responses"),
        (
            "/codex/launch/11111111-1111-4111-8111-111111111111/responses/compact",
            "/responses/compact",
        ),
        ("/codex/pid/42?x=1", "?x=1"),
        ("/codex/pids/42/responses", "/pids/42/responses"),
        ("/codex", ""),
    ] {
        assert_eq!(upstream(sent), upstream_path, "{sent}");
    }
}

#[test]
fn a_pid_goes_right_after_the_prefix() {
    assert_eq!(
        with_pid("/codex/responses?a=1", 42).as_deref(),
        Some("/codex/pid/42/responses?a=1")
    );
    assert_eq!(with_pid("/codex", 42), None);
}

#[test]
fn a_path_with_a_pid_or_a_launch_already_names_its_client() {
    assert!(names_client("/codex/pid/42/responses"));
    assert!(names_client("/codex/launch/u/responses"));
    assert!(!names_client("/codex/responses"));
    assert!(!names_client("/codex/responses?next=/pid/42/x"));
}
