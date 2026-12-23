use super::masked;

#[test]
fn masked_secrets_in_a_command_are_replaced_and_the_rest_is_kept() {
    for (text, expected) in [
        (
            "curl -H 'Authorization: Bearer abc.def' https://example.com/a",
            "curl -H 'Authorization: Bearer *** https://example.com/a",
        ),
        (
            "curl -H \"X-Api-Key: abc\" example.com",
            "curl -H \"X-Api-Key: *** example.com",
        ),
        (
            "PGPASSWORD=hunter2 psql -d app",
            "PGPASSWORD=*** psql -d app",
        ),
        ("deploy --token abc --force", "deploy --token *** --force"),
        ("deploy --token=abc --force", "deploy --token=*** --force"),
        (
            "psql postgres://app:hunter2@db.example.com/app",
            "psql postgres://***@db.example.com/app",
        ),
        (
            "echo ghp_abcdef123456 | gh auth login",
            "echo *** | gh auth login",
        ),
    ] {
        assert_eq!(masked(text), expected);
    }
}

#[test]
fn masked_plain_commands_and_paths_are_unchanged() {
    for text in [
        "pkill -f \"herdr-app$\"",
        "rg -n token src/lexer.rs",
        "cargo test --test tokens",
        "git clone https://example.com/a@b/c.git",
        "sed -n 1,20p src/skills/basic.md",
    ] {
        assert_eq!(masked(text), text);
    }
}
