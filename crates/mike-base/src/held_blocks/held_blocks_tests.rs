use serde_json::json;

use super::*;
use RequestRef::InFlight;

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
    assert_eq!(observation.root, InFlight(10));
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
    assert_eq!(repeats[0].repeat_of, Some(InFlight(10)));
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
    let carriers: Vec<(Carrier, Option<RequestRef>)> = observation
        .delivered
        .iter()
        .map(|d| (d.carrier, d.repeat_of))
        .collect();
    assert_eq!(
        carriers,
        [(Carrier::Client, None), (Carrier::Proxy, Some(InFlight(2)))]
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
    assert_eq!(observation.root, InFlight(50));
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
    let kinds: Vec<(Carrier, Option<RequestRef>)> = observation
        .delivered
        .iter()
        .map(|d| (d.carrier, d.repeat_of))
        .collect();
    assert_eq!(
        kinds,
        [
            (Carrier::Context, None),
            (Carrier::Client, Some(InFlight(7)))
        ]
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
    bind(&id, 9, 1_000);
    let key = scan::blocks_in(IDENTITY).remove(0);
    restore(&id, 500, vec![(key.clone(), 500)]);
    assert_eq!(holds(&id, &key), Some(false));
    restore(&id, 1_200, vec![(key.clone(), 1_200)]);
    assert_eq!(holds(&id, &key), Some(true));
    Ok(())
}

#[test]
fn restore_never_replaces_a_root_still_in_flight() -> anyhow::Result<()> {
    let id = session();
    let body = create(&[user("hi")]);
    recorded(observe(&id, 3, &body, &body))?;
    let key = scan::blocks_in(IDENTITY).remove(0);
    restore(&id, 9_000_000, vec![(key.clone(), 9_000_000)]);
    assert_eq!(holds(&id, &key), Some(false));
    assert_eq!(root(&id), Some(InFlight(3)));
    Ok(())
}

#[test]
fn bind_names_later_repeats_by_the_captured_id() -> anyhow::Result<()> {
    let id = session();
    let first = create(&[user(&format!("hi\n{IDENTITY}"))]);
    recorded(observe(&id, 21, &create(&[user("hi")]), &first))?;
    bind(&id, 21, 1_047_800);
    assert_eq!(root(&id), Some(RequestRef::Captured(1_047_800)));
    let again = cont(&format!("next\n{IDENTITY}"));
    let observation = recorded(observe(&id, 22, &again, &again))?;
    let repeats: Vec<Option<RequestRef>> = observation.repeats().map(|d| d.repeat_of).collect();
    assert_eq!(repeats, [Some(RequestRef::Captured(1_047_800))]);
    Ok(())
}

#[test]
fn settled_names_this_request_by_its_captured_id() -> anyhow::Result<()> {
    let id = session();
    let body = create(&[
        user(&format!("old\n{ROSTER}")),
        json!({"role": "assistant", "content": [{"type": "text", "text": "ok"}]}),
        user(&format!("new\n{ROSTER}")),
    ]);
    let observation = recorded(observe(&id, 31, &body, &body))?.settled(31, 2_000);
    assert_eq!(observation.root, RequestRef::Captured(2_000));
    let repeats: Vec<Option<u64>> = observation
        .repeats()
        .map(|d| d.repeat_of.and_then(RequestRef::captured))
        .collect();
    assert_eq!(repeats, [Some(2_000)]);
    Ok(())
}

#[test]
fn abandon_takes_back_what_an_uncaptured_request_delivered() -> anyhow::Result<()> {
    let id = session();
    let first = create(&[user("hi")]);
    recorded(observe(&id, 41, &first, &first))?;
    bind(&id, 41, 3_000);
    let next = cont(&format!("next\n{ROSTER}"));
    recorded(observe(&id, 42, &next, &next))?;
    assert_eq!(holds_text(&id, ROSTER), Some(true));
    abandon(&id, 42);
    assert_eq!(holds_text(&id, ROSTER), Some(false));
    assert_eq!(root(&id), Some(RequestRef::Captured(3_000)));
    Ok(())
}

#[test]
fn abandon_of_the_root_request_forgets_the_session() -> anyhow::Result<()> {
    let id = session();
    let first = create(&[user(&format!("hi\n{IDENTITY}"))]);
    recorded(observe(&id, 51, &first, &first))?;
    abandon(&id, 51);
    assert!(!knows(&id));
    Ok(())
}

#[test]
fn adopt_continue_with_no_known_root_starts_an_unrooted_record() -> anyhow::Result<()> {
    let id = session();
    let body = cont(&format!("x\n{IDENTITY}"));
    let observation = recorded(adopt(&id, 4, &body, &body))?;
    assert_eq!(observation.root, RequestRef::UNROOTED);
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
    let missed: Vec<(&str, Option<RequestRef>)> = observation
        .missed()
        .map(|d| (d.key.source.as_str(), d.repeat_of))
        .collect();
    assert_eq!(missed, [("proxy-self-identity", Some(InFlight(1)))]);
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

#[test]
fn a_block_noted_as_sent_is_held_before_a_request_carries_it_and_is_no_repeat_after()
-> anyhow::Result<()> {
    let id = session();
    recorded(observe(
        &id,
        30,
        &create(&[user("hi")]),
        &create(&[user("hi")]),
    ))?;
    assert_eq!(holds_text(&id, ROSTER), Some(false));
    note_sent(&id, ROSTER);
    assert_eq!(holds_text(&id, ROSTER), Some(true));
    assert_eq!(holds_source(&id, "proxy-workspace-briefing"), Some(true));
    let carried = cont(&format!("next\n{ROSTER}"));
    let observation = recorded(observe(&id, 31, &carried, &carried))?;
    assert_eq!(observation.repeats().count(), 0);
    assert_eq!(holds_text(&id, ROSTER), Some(true));
    Ok(())
}

#[test]
fn a_compaction_drops_what_the_old_root_held_and_moves_the_root() -> anyhow::Result<()> {
    let id = session();
    recorded(observe(
        &id,
        40,
        &create(&[user("hi")]),
        &create(&[user(&format!("hi\n{IDENTITY}"))]),
    ))?;
    assert_eq!(root(&id), Some(InFlight(40)));
    assert_eq!(holds_text(&id, IDENTITY), Some(true));
    let summary = user(
        "This session is being continued from a previous conversation that ran out of context.",
    );
    let compacted = create(&[summary]);
    recorded(observe(&id, 50, &compacted, &compacted))?;
    assert_eq!(root(&id), Some(InFlight(50)));
    assert_eq!(holds_text(&id, IDENTITY), Some(false));
    Ok(())
}

#[test]
fn an_unknown_session_answers_none_unless_a_block_was_noted_as_sent() {
    let id = session();
    assert_eq!(holds_text(&id, ROSTER), None);
    assert_eq!(root(&id), None);
    note_sent(&id, ROSTER);
    assert_eq!(holds_text(&id, ROSTER), Some(true));
    assert_eq!(holds_text(&id, IDENTITY), None);
}

#[test]
fn a_block_handed_out_that_the_next_request_does_not_carry_is_not_held() -> anyhow::Result<()> {
    let id = session();
    recorded(observe(
        &id,
        80,
        &create(&[user("hi")]),
        &create(&[user("hi")]),
    ))?;
    note_sent(&id, ROSTER);
    assert_eq!(holds_text(&id, ROSTER), Some(true));
    begin(&id, 81, &cont("next, without the roster"));
    assert_eq!(holds_text(&id, ROSTER), Some(false));
    Ok(())
}

#[test]
fn a_create_request_is_what_the_session_holds_before_its_stages_run() -> anyhow::Result<()> {
    let id = session();
    let first = create(&[user(&format!("hi\n{IDENTITY}"))]);
    recorded(observe(&id, 90, &first, &first))?;
    let recreated = create(&[user("hi again, the identity dropped")]);
    begin(&id, 91, &recreated);
    assert_eq!(holds_text(&id, IDENTITY), Some(false));
    assert_eq!(root(&id), Some(InFlight(91)));
    let observation = recorded(observe(&id, 91, &recreated, &recreated))?;
    assert_eq!(
        observation.missed().count(),
        1,
        "the replay miss is still judged against the root before the begun one"
    );
    Ok(())
}

#[test]
fn restored_epoch_reports_no_missed_replay() -> anyhow::Result<()> {
    let id = session();
    let key = scan::blocks_in(IDENTITY).remove(0);
    restore(&id, 700, vec![(key, 650)]);
    let recreated = create(&[
        user("hi"),
        json!({"role": "assistant", "content": [{"type": "text", "text": "ok"}]}),
        user("next"),
    ]);
    let observation = recorded(adopt(&id, 700, &recreated, &recreated))?;
    assert_eq!(observation.missed().count(), 0);
    assert_eq!(root(&id), Some(RequestRef::Captured(700)));
    Ok(())
}

#[test]
fn restore_many_restores_every_session_it_is_given() {
    let (a, b) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    let key = scan::blocks_in(IDENTITY).remove(0);
    let rows = |root: u64| crate::store::persistence::held_blocks::HeldRows {
        root,
        held: vec![(key.clone(), root)],
    };
    assert_eq!(restore_many(vec![(a, rows(40)), (b, rows(41))]), 2);
    assert_eq!(holds(&a.to_string(), &key), Some(true));
    assert_eq!(root(&b.to_string()), Some(RequestRef::Captured(41)));
}
