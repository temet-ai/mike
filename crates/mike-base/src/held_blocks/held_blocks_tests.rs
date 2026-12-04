use serde_json::json;

use super::*;

const IDENTITY: &str =
    "<system-reminder source=\"proxy-self-identity\">\nsession_id is: abc\n</system-reminder>";
const ROSTER: &str =
    "<system-reminder source=\"proxy-workspace-briefing\">\nroster\n</system-reminder>";

fn session() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn user(text: &str) -> serde_json::Value {
    json!({"role": "user", "content": [{"type": "text", "text": text}]})
}

fn create(messages: &[serde_json::Value]) -> Vec<u8> {
    json!({"thread": {"type": "create"}, "messages": messages})
        .to_string()
        .into_bytes()
}

fn cont(text: &str) -> Vec<u8> {
    json!({"thread": {"type": "continue", "previous_message_id": "m"}, "messages": [user(text)]})
        .to_string()
        .into_bytes()
}

fn recorded(observed: Observed) -> anyhow::Result<Observation> {
    match observed {
        Observed::Recorded(observation) => Ok(observation),
        other => anyhow::bail!("expected a recorded observation, got {other:?}"),
    }
}

#[test]
fn observe_first_request_records_the_proxy_block_once() -> anyhow::Result<()> {
    let id = session();
    let original = create(&[user("hi")]);
    let sent = create(&[user(&format!("hi\n{IDENTITY}"))]);
    let observation = recorded(observe(&id, 10, &original, &sent))?;
    assert_eq!(observation.root, 10);
    assert_eq!(observation.delivered.len(), 1);
    assert_eq!(observation.delivered[0].carrier, Carrier::Proxy);
    assert_eq!(observation.repeats().count(), 0);
    Ok(())
}

#[test]
fn observe_client_resends_a_block_the_proxy_gave_is_a_client_repeat() -> anyhow::Result<()> {
    let id = session();
    let first = create(&[user(&format!("hi\n{IDENTITY}"))]);
    recorded(observe(&id, 10, &create(&[user("hi")]), &first))?;
    let again = cont(&format!("next\n{}", IDENTITY.replace('<', "&lt;")));
    let observation = recorded(observe(&id, 11, &again, &again))?;
    let repeats: Vec<&Delivered> = observation.repeats().collect();
    assert_eq!(repeats.len(), 1);
    assert_eq!(repeats[0].carrier, Carrier::Client);
    assert_eq!(repeats[0].repeat_of, Some(10));
    Ok(())
}

#[test]
fn observe_both_senders_in_one_request_flags_the_second_copy() -> anyhow::Result<()> {
    let id = session();
    recorded(observe(
        &id,
        1,
        &create(&[user("hi")]),
        &create(&[user("hi")]),
    ))?;
    let original = cont(&format!("next\n{IDENTITY}"));
    let sent = cont(&format!("next\n{IDENTITY}\n{IDENTITY}"));
    let observation = recorded(observe(&id, 2, &original, &sent))?;
    let carriers: Vec<(Carrier, Option<u64>)> = observation
        .delivered
        .iter()
        .map(|d| (d.carrier, d.repeat_of))
        .collect();
    assert_eq!(
        carriers,
        [(Carrier::Client, None), (Carrier::Proxy, Some(2))]
    );
    Ok(())
}

#[test]
fn observe_after_a_compaction_a_block_the_summary_dropped_is_not_a_repeat() -> anyhow::Result<()> {
    let id = session();
    recorded(observe(
        &id,
        1,
        &create(&[user("hi")]),
        &create(&[user(&format!("hi\n{IDENTITY}"))]),
    ))?;
    let compacted = create(&[user(
        "This session is being continued from a previous conversation",
    )]);
    let sent = create(&[user(&format!(
        "This session is being continued from a previous conversation\n{IDENTITY}"
    ))]);
    let observation = recorded(observe(&id, 50, &compacted, &sent))?;
    assert_eq!(observation.root, 50);
    assert_eq!(observation.repeats().count(), 0);
    Ok(())
}

#[test]
fn observe_create_keeps_blocks_the_preserved_history_still_carries() -> anyhow::Result<()> {
    let id = session();
    let body = create(&[
        user(&format!("old\n{ROSTER}")),
        json!({"role": "assistant", "content": [{"type": "text", "text": "ok"}]}),
        user(&format!("new\n{ROSTER}")),
    ]);
    let observation = recorded(observe(&id, 7, &body, &body))?;
    let kinds: Vec<(Carrier, Option<u64>)> = observation
        .delivered
        .iter()
        .map(|d| (d.carrier, d.repeat_of))
        .collect();
    assert_eq!(
        kinds,
        [(Carrier::Context, None), (Carrier::Client, Some(7))]
    );
    Ok(())
}

#[test]
fn observe_continue_with_no_known_root_is_root_unknown() {
    let id = session();
    assert!(matches!(
        observe(&id, 3, &cont("x"), &cont("x")),
        Observed::RootUnknown
    ));
}

#[test]
fn holds_after_a_delivery_is_true_and_unknown_before() -> anyhow::Result<()> {
    let id = session();
    assert_eq!(holds_text(&id, IDENTITY), None);
    recorded(observe(
        &id,
        1,
        &create(&[user("hi")]),
        &create(&[user(&format!("hi\n{IDENTITY}"))]),
    ))?;
    assert_eq!(holds_text(&id, IDENTITY), Some(true));
    assert_eq!(holds_text(&id, ROSTER), Some(false));
    assert_eq!(holds_source(&id, "proxy-self-identity"), Some(true));
    Ok(())
}

#[test]
fn restore_older_root_than_memory_is_ignored() -> anyhow::Result<()> {
    let id = session();
    recorded(observe(
        &id,
        9,
        &create(&[user("hi")]),
        &create(&[user("hi")]),
    ))?;
    let key = scan::blocks_in(IDENTITY).remove(0);
    restore(&id, 5, vec![(key.clone(), 5)]);
    assert_eq!(holds(&id, &key), Some(false));
    restore(&id, 12, vec![(key.clone(), 12)]);
    assert_eq!(holds(&id, &key), Some(true));
    Ok(())
}

#[test]
fn adopt_continue_with_no_known_root_starts_an_unrooted_record() -> anyhow::Result<()> {
    let id = session();
    let body = cont(&format!("x\n{IDENTITY}"));
    let observation = recorded(adopt(&id, 4, &body, &body))?;
    assert_eq!(observation.root, 0);
    assert_eq!(observation.delivered.len(), 1);
    assert_eq!(holds_text(&id, IDENTITY), Some(true));
    Ok(())
}

#[test]
fn observe_recreate_that_drops_a_held_block_records_a_replay_miss() -> anyhow::Result<()> {
    let id = session();
    let first = create(&[user(&format!("hi\n{IDENTITY}"))]);
    recorded(observe(&id, 1, &create(&[user("hi")]), &first))?;
    let recreated = create(&[
        user("hi"),
        json!({"role": "assistant", "content": [{"type": "text", "text": "ok"}]}),
        user("next"),
    ]);
    let observation = recorded(observe(&id, 9, &recreated, &recreated))?;
    let missed: Vec<(&str, Option<u64>)> = observation
        .missed()
        .map(|d| (d.key.source.as_str(), d.repeat_of))
        .collect();
    assert_eq!(missed, [("proxy-self-identity", Some(1))]);
    assert_eq!(observation.repeats().count(), 0);
    Ok(())
}

#[test]
fn observe_compaction_that_drops_a_held_block_is_not_a_replay_miss() -> anyhow::Result<()> {
    let id = session();
    let first = create(&[user(&format!("hi\n{IDENTITY}"))]);
    recorded(observe(&id, 1, &create(&[user("hi")]), &first))?;
    let compacted = create(&[user(
        "This session is being continued from a previous conversation that ran out of context.",
    )]);
    let observation = recorded(observe(&id, 9, &compacted, &compacted))?;
    assert_eq!(observation.missed().count(), 0);
    Ok(())
}
