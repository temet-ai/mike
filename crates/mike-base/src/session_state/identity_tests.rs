use serde_json::json;

use super::*;

#[test]
fn permission_mode_of_args_reads_split_and_joined_flag() {
    assert_eq!(
        permission_mode_of_args(&json!(["--model", "x", "--permission-mode", "acceptEdits"])),
        Some("acceptEdits".to_owned())
    );
    assert_eq!(
        permission_mode_of_args(&json!(["--permission-mode=plan"])),
        Some("plan".to_owned())
    );
}

#[test]
fn permission_mode_of_args_without_flag_is_none() {
    assert_eq!(permission_mode_of_args(&json!(["--model", "x"])), None);
    assert_eq!(permission_mode_of_args(&json!(["--permission-mode"])), None);
    assert_eq!(permission_mode_of_args(&json!({})), None);
}
