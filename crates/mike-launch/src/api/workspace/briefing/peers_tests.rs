use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::{ROSTER_PEER_LIMIT, RosterDelivery, RosterUpdate, next_roster_delivery, peers_section};
use crate::api::workspace::roster::RosterEntryDto;
use crate::session_state::{LaunchedFor, Launcher};

fn peer_at(minutes_ago: i64, now: DateTime<Utc>) -> RosterEntryDto {
    RosterEntryDto {
        observation: None,
        session_id: Uuid::new_v4(),
        is_self: false,
        cwd: "/repo".to_string(),
        worktree: None,
        registered_via: "hook".to_string(),
        registered_at: (now - Duration::hours(3)).to_rfc3339(),
        lease_expires_at: (now + Duration::minutes(10)).to_rfc3339(),
        released_at: None,
        liveness: "live",
        name: None,
        role: None,
        instructions: None,
        goal: Some("working on the roster".to_string()),
        next_steps: None,
        busy: false,
        last_request_at: Some((now - Duration::minutes(minutes_ago)).to_rfc3339()),
        newest_request_number: Some(1),
        machine: None,
        launcher: None,
        launched_for: None,
        channel_present: false,
        channel_cse_id: None,
        heartbeat_age_seconds: None,
        heartbeat_interval_seconds: None,
        idle_seconds: None,
        session_state: None,
        session_state_at: None,
        reply_channel_open: false,
        reply_channel_opened_at: None,
        last_inbound_message_at: None,
        post_turn_summary: None,
        post_turn_summary_at: None,
        client_version: None,
        liveness_source: "lease",
    }
}

fn uncaptured(heartbeat_age_seconds: Option<i64>, now: DateTime<Utc>) -> RosterEntryDto {
    let mut peer = peer_at(0, now);
    peer.last_request_at = None;
    peer.newest_request_number = None;
    peer.heartbeat_age_seconds = heartbeat_age_seconds;
    peer
}

fn me(now: DateTime<Utc>) -> RosterEntryDto {
    let mut own = peer_at(0, now);
    own.is_self = true;
    own
}

fn peer_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("- ")).collect()
}

fn update(delivery: RosterDelivery) -> anyhow::Result<RosterUpdate> {
    match delivery {
        RosterDelivery::Full(update) | RosterDelivery::Changes(update) => Ok(update),
        RosterDelivery::Unchanged => anyhow::bail!("expected a delivery, got Unchanged"),
    }
}

#[test]
fn peers_section_thirty_peers_lists_twenty_and_a_more_line() {
    let now = Utc::now();
    let mut roster = vec![me(now)];
    roster.extend((0..30).map(|i| peer_at(i, now)));
    let text = peers_section(&roster, now);
    assert_eq!(peer_lines(&text).len(), ROSTER_PEER_LIMIT, "{text}");
    assert!(
        text.contains("10 more registered on this project are not listed; get_workspace_roster lists them all."),
        "{text}"
    );
    let first = roster[1].session_id.to_string();
    let last_shown = roster[20].session_id.to_string();
    let first_hidden = roster[21].session_id.to_string();
    assert!(peer_lines(&text)[0].contains(&first), "{text}");
    assert!(text.contains(&last_shown), "{text}");
    assert!(!text.contains(&first_hidden), "{text}");
}

#[test]
fn peers_section_under_the_limit_has_no_more_line() {
    let now = Utc::now();
    let roster = vec![me(now), peer_at(1, now), peer_at(2, now)];
    let text = peers_section(&roster, now);
    assert_eq!(peer_lines(&text).len(), 2, "{text}");
    assert!(!text.contains("not listed"), "{text}");
}

#[test]
fn peers_section_uncaptured_peer_with_old_heartbeat_is_left_out() {
    let now = Utc::now();
    let silent = uncaptured(Some(30 * 60), now);
    let recent = uncaptured(Some(29 * 60), now);
    let roster = vec![me(now), silent.clone(), recent.clone()];
    let text = peers_section(&roster, now);
    assert!(!text.contains(&silent.session_id.to_string()), "{text}");
    assert!(
        text.contains(&format!(
            "{} [live, uncaptured — pull-only]",
            recent.session_id
        )),
        "{text}"
    );
}

#[test]
fn peers_section_captured_peer_with_old_heartbeat_is_kept() {
    let now = Utc::now();
    let mut captured = peer_at(5, now);
    captured.heartbeat_age_seconds = Some(3 * 60 * 60);
    let roster = vec![me(now), captured.clone()];
    assert!(peers_section(&roster, now).contains(&captured.session_id.to_string()));
}

#[test]
fn peers_section_ranks_newest_request_then_heartbeat_first() {
    let now = Utc::now();
    let old_request = peer_at(40, now);
    let heartbeat_only = uncaptured(Some(60), now);
    let new_request = peer_at(0, now);
    let roster = vec![
        me(now),
        old_request.clone(),
        heartbeat_only.clone(),
        new_request.clone(),
    ];
    let text = peers_section(&roster, now);
    let lines = peer_lines(&text);
    assert!(
        lines[0].contains(&new_request.session_id.to_string()),
        "{text}"
    );
    assert!(
        lines[1].contains(&heartbeat_only.session_id.to_string()),
        "{text}"
    );
    assert!(
        lines[2].contains(&old_request.session_id.to_string()),
        "{text}"
    );
}

#[test]
fn next_roster_delivery_first_delivery_is_the_full_section() -> anyhow::Result<()> {
    let now = Utc::now();
    let roster = vec![me(now), peer_at(1, now)];
    let delivery = next_roster_delivery(None, &roster, now);
    assert!(delivery.is_full());
    let full = update(delivery)?;
    assert_eq!(full.text, peers_section(&roster, now));
    assert_eq!(full.delivered.len(), 1);
    Ok(())
}

#[test]
fn next_roster_delivery_one_joined_one_left_carries_only_those_two() -> anyhow::Result<()> {
    let now = Utc::now();
    let stays = peer_at(1, now);
    let mut leaves = peer_at(2, now);
    leaves.name = Some("leaving-seat".to_string());
    let first = update(next_roster_delivery(
        None,
        &[me(now), stays.clone(), leaves.clone()],
        now,
    ))?;

    let mut joins = peer_at(0, now);
    joins.goal = Some("just arrived".to_string());
    let second = next_roster_delivery(
        Some(&first.delivered),
        &[me(now), stays.clone(), joins.clone()],
        now,
    );
    let RosterDelivery::Changes(changes) = second else {
        anyhow::bail!("expected Changes, got {second:?}");
    };
    let joined_lines = peer_lines(&changes.text);
    assert_eq!(joined_lines.len(), 1, "{}", changes.text);
    assert!(joined_lines[0].contains(&joins.session_id.to_string()));
    assert!(joined_lines[0].contains("just arrived"));
    assert!(
        changes.text.contains("Left: leaving-seat"),
        "{}",
        changes.text
    );
    assert!(
        !changes.text.contains(&stays.session_id.to_string()),
        "{}",
        changes.text
    );
    assert_eq!(changes.delivered.len(), 2);
    Ok(())
}

#[test]
fn next_roster_delivery_liveness_busy_and_goal_wording_are_not_a_change() -> anyhow::Result<()> {
    let now = Utc::now();
    let mut a = peer_at(1, now);
    let mut b = peer_at(2, now);
    let first = update(next_roster_delivery(
        None,
        &[me(now), a.clone(), b.clone()],
        now,
    ))?;

    a.liveness = "stale";
    a.busy = true;
    a.goal = Some("rewritten by a side call".to_string());
    a.next_steps = Some("new next steps".to_string());
    a.name = Some("renamed-by-side-call".to_string());
    b.last_request_at = Some(now.to_rfc3339());
    let later = now + Duration::minutes(1);
    assert_eq!(
        next_roster_delivery(Some(&first.delivered), &[me(now), a, b], later),
        RosterDelivery::Unchanged
    );
    Ok(())
}

#[test]
fn next_roster_delivery_hidden_peer_joins_when_a_place_frees() -> anyhow::Result<()> {
    let now = Utc::now();
    let mut roster = vec![me(now)];
    roster.extend((0..21).map(|i| peer_at(i, now)));
    let first = update(next_roster_delivery(None, &roster, now))?;
    assert_eq!(first.delivered.len(), ROSTER_PEER_LIMIT);

    let hidden = roster[21].session_id;
    let gone = roster.remove(1);
    let RosterDelivery::Changes(changes) =
        next_roster_delivery(Some(&first.delivered), &roster, now)
    else {
        anyhow::bail!("expected Changes");
    };
    assert!(
        changes.text.contains(&format!("Left: {}", gone.session_id)),
        "{}",
        changes.text
    );
    assert!(
        changes.text.contains(&hidden.to_string()),
        "{}",
        changes.text
    );
    assert_eq!(changes.delivered.len(), ROSTER_PEER_LIMIT);
    Ok(())
}

#[test]
fn next_roster_delivery_reordering_past_the_limit_is_not_a_change() -> anyhow::Result<()> {
    let now = Utc::now();
    let mut roster = vec![me(now)];
    roster.extend((0..25).map(|i| peer_at(i, now)));
    let first = update(next_roster_delivery(None, &roster, now))?;
    for peer in roster.iter_mut().skip(21) {
        peer.last_request_at = Some(now.to_rfc3339());
    }
    assert_eq!(
        next_roster_delivery(Some(&first.delivered), &roster, now),
        RosterDelivery::Unchanged
    );
    Ok(())
}

#[test]
fn peers_section_program_started_peer_names_who_started_it() {
    let now = Utc::now();
    let mut review = peer_at(1, now);
    review.launcher = Some(Launcher::TemetWork);
    review.launched_for = Some(LaunchedFor {
        issue: Some("temet-ai/mike#629".to_owned()),
        stage: Some("review".to_owned()),
        role: Some("reviewer".to_owned()),
        ..LaunchedFor::default()
    });
    let mut other = peer_at(2, now);
    other.launcher = Some(Launcher::OtherProgram);
    let mut person = peer_at(3, now);
    person.launcher = Some(Launcher::Person);
    let text = peers_section(&[me(now), review, other, person, peer_at(4, now)], now);
    let lines = peer_lines(&text);
    assert_eq!(lines.len(), 4, "{text}");
    assert!(
        lines[0].ends_with(" — started by temet_work for mike#629 review (reviewer)"),
        "{text}"
    );
    assert!(lines[1].ends_with(" — started by other_program"), "{text}");
    assert!(!lines[2].contains("started by"), "{text}");
    assert!(!lines[3].contains("started by"), "{text}");
}
