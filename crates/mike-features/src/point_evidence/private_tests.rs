use serde_json::{Value, json};

use super::private::{TAKEN_OUT, clean_facts, programs};

fn cleaned(facts: Value) -> (Value, Vec<String>) {
    let Value::Object(mut facts) = facts else {
        return (Value::Null, Vec::new());
    };
    let lost = clean_facts(&mut facts);
    (Value::Object(facts), lost)
}

#[test]
fn programs_name_what_ran_and_nothing_it_was_given() {
    for (command, shown) in [
        ("cargo nextest run -p mike-base", "cargo nextest"),
        ("KEY=abc ./ship.sh --to prod.example", "ship.sh"),
        (
            "git commit -m 'for Ann' && curl -H 'X: secret' https://x.example",
            "git commit, curl",
        ),
        ("", TAKEN_OUT),
    ] {
        assert_eq!(programs(command), shown, "{command}");
    }
}

#[test]
fn clean_facts_takes_secrets_and_commands_out_and_names_what_lost_them() {
    let key = format!("sk-ant-{}", "a1B2".repeat(6));
    let (facts, mut lost) = cleaned(json!({
        "reply": format!("I used {key} and it worked."),
        "log": "password: hunter2hunter2, then done",
        "address": "postgres://mike:pa55word@db.example:5432/x",
        "settings": { "api_token": "0123456789", "tokens": 12 },
        "steps": [{ "command": "git commit -m 'for Ann'", "note": "done" }],
        "request": "basic understanding of the token: it expires; see https://localhost:9989/api/requests",
        "count": 3,
    }));
    lost.sort();
    assert_eq!(lost, ["address", "log", "reply", "settings", "steps"]);
    assert_eq!(facts["reply"], format!("I used {TAKEN_OUT} and it worked."));
    assert_eq!(facts["log"], format!("password: {TAKEN_OUT}, then done"));
    assert_eq!(
        facts["address"],
        format!("postgres://mike:{TAKEN_OUT}@db.example:5432/x")
    );
    assert_eq!(
        facts["settings"],
        json!({ "api_token": TAKEN_OUT, "tokens": 12 })
    );
    assert_eq!(
        facts["steps"][0],
        json!({ "command": "git commit", "note": "done" })
    );
}

#[test]
fn clean_facts_takes_a_whole_private_key_out() {
    let text =
        "a\n-----BEGIN OPENSSH PRIVATE KEY-----\nabc\ndef\n-----END OPENSSH PRIVATE KEY-----\nb";
    let (facts, lost) = cleaned(json!({ "file": text }));
    assert_eq!(facts["file"], format!("a\n{TAKEN_OUT}\nb"));
    assert_eq!(lost, ["file"]);
}
