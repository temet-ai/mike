use super::*;

fn made_up_key(prefix: &str) -> String {
    format!("{prefix}{}", "a1B2".repeat(6))
}

#[test]
fn scrub_takes_out_keys_accounts_and_people() {
    let key = made_up_key("ghp_");
    let long = made_up_key("");
    let text = format!(
        "curl -H 'Authorization: Bearer {key}' https://me:{long}@host.example/x\n\
         API_KEY={long} tool --token {long}\n\
         mail to someone@host.example from /home/someone/work at 10.1.2.3"
    );
    let clean = scrub(&text);
    for private in [key.as_str(), long.as_str(), "someone", "10.1.2.3"] {
        assert!(!clean.contains(private), "{private} is left in {clean}");
    }
    assert!(clean.contains("curl -H"));
    assert!(clean.contains("~/work"));
}

#[test]
fn scrub_leaves_ordinary_output_as_it_is() {
    for text in [
        "test result: ok. 144 passed; 0 failed; finished in 2.31s",
        "error: path must be shorter than SUN_LEN on x86_64-unknown-linux-gnu",
        "listening on 127.0.0.1:8080",
        "the parser counts tokens and the keyboard works",
        "skip_checks after a successful run",
    ] {
        assert_eq!(scrub(text), text);
        assert!(!holds_a_private_detail(text), "{text}");
    }
}

#[test]
fn a_call_that_opens_a_credential_store_is_recognised() {
    for command in [
        "cat .env",
        "source ./deploy/.env.local && run",
        "cat ~/.ssh/id_ed25519",
        "printenv | sort",
        "ls; env | grep PATH",
        "gh auth token",
    ] {
        assert!(opens_a_credential_store(command), "{command}");
    }
    for command in ["cat environment.md", "python -m venv x", "grep -r env src"] {
        assert!(!opens_a_credential_store(command), "{command}");
    }
}
