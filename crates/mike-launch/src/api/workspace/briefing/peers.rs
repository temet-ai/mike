use std::collections::HashSet;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::api::workspace::roster::RosterEntryDto;
use crate::session_state::{LaunchedFor, Launcher};

pub const ROSTER_PEER_LIMIT: usize = 20;

pub(super) const BRIEFING_STALE_GRACE_MINUTES: i64 = 30;

const UNCAPTURED_SILENCE_LIMIT_SECONDS: i64 = BRIEFING_STALE_GRACE_MINUTES * 60;

fn parse_time(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

fn peer_is_actionable(peer: &RosterEntryDto, now: DateTime<Utc>) -> bool {
    match peer.liveness {
        "ended" => false,
        "stale" => parse_time(&peer.lease_expires_at).is_none_or(|expires_at| {
            now - expires_at < chrono::Duration::minutes(BRIEFING_STALE_GRACE_MINUTES)
        }),
        _ => true,
    }
}

fn uncaptured_and_silent(peer: &RosterEntryDto) -> bool {
    peer.last_request_at.is_none()
        && peer
            .heartbeat_age_seconds
            .is_some_and(|age| age >= UNCAPTURED_SILENCE_LIMIT_SECONDS)
}

fn peer_is_listed(peer: &RosterEntryDto, now: DateTime<Utc>) -> bool {
    !peer.is_self && peer_is_actionable(peer, now) && !uncaptured_and_silent(peer)
}

fn last_active_at(peer: &RosterEntryDto, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    peer.last_request_at
        .as_deref()
        .and_then(parse_time)
        .or_else(|| {
            peer.heartbeat_age_seconds
                .map(|age| now - chrono::Duration::seconds(age))
        })
}

pub(super) fn ranked_peers(roster: &[RosterEntryDto], now: DateTime<Utc>) -> Vec<&RosterEntryDto> {
    let mut peers: Vec<&RosterEntryDto> =
        roster.iter().filter(|p| peer_is_listed(p, now)).collect();
    peers.sort_by(|a, b| {
        last_active_at(b, now)
            .cmp(&last_active_at(a, now))
            .then_with(|| parse_time(&b.lease_expires_at).cmp(&parse_time(&a.lease_expires_at)))
            .then_with(|| a.session_id.cmp(&b.session_id))
    });
    peers
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

fn peer_label(peer: &RosterEntryDto) -> String {
    non_empty(peer.name.as_deref())
        .map(str::to_string)
        .unwrap_or_else(|| peer.session_id.to_string())
}

fn peer_bracket(peer: &RosterEntryDto, capture_suffix: &str) -> String {
    match non_empty(peer.role.as_deref()) {
        Some(role) => format!("{role}, {}{}", peer.liveness, capture_suffix),
        None => format!("{}{}", peer.liveness, capture_suffix),
    }
}

fn started_by(peer: &RosterEntryDto) -> Option<String> {
    let launcher = peer.launcher.filter(|l| *l != Launcher::Person)?;
    let started = format!(" — started by {}", launcher.as_str());
    let what_for = peer.launched_for.as_ref().and_then(LaunchedFor::phrase);
    Some(match what_for {
        Some(what_for) => format!("{started} for {what_for}"),
        None => started,
    })
}

fn peer_line(peer: &RosterEntryDto) -> String {
    let goal_text = peer.goal.as_deref().unwrap_or("(no stated goal)");
    let worktree_suffix = peer
        .worktree
        .as_deref()
        .map(|w| format!(", worktree {w}"))
        .unwrap_or_default();
    let capture_suffix = if peer.last_request_at.is_none() {
        ", uncaptured — pull-only"
    } else {
        ""
    };
    format!(
        "- {} [{}] — {} — cwd: {}{}{}\n",
        peer_label(peer),
        peer_bracket(peer, capture_suffix),
        goal_text,
        peer.cwd,
        worktree_suffix,
        started_by(peer).unwrap_or_default()
    )
}

fn shown_peers<'a>(ranked: &'a [&'a RosterEntryDto]) -> &'a [&'a RosterEntryDto] {
    &ranked[..ranked.len().min(ROSTER_PEER_LIMIT)]
}

pub(super) fn peers_section(roster: &[RosterEntryDto], now: DateTime<Utc>) -> String {
    let registered = roster.iter().filter(|r| !r.is_self).count();
    let ranked = ranked_peers(roster, now);
    if ranked.is_empty() {
        return if registered == 0 {
            "No other sessions are active on this project.\n\n".to_string()
        } else {
            format!(
                "No other sessions are active on this project ({registered} registered but stale, last heartbeat over {BRIEFING_STALE_GRACE_MINUTES} minutes ago).\n\n"
            )
        };
    }
    let shown = shown_peers(&ranked);
    let not_listed = registered - shown.len();
    let mut out = if not_listed == 0 {
        format!(
            "{} other session(s) registered on this project:\n",
            shown.len()
        )
    } else {
        format!(
            "{} other session(s) on this project, most recently active first:\n",
            shown.len()
        )
    };
    for peer in shown {
        out.push_str(&peer_line(peer));
    }
    if not_listed > 0 {
        out.push_str(&format!(
            "{not_listed} more registered on this project are not listed; get_workspace_roster lists them all.\n"
        ));
    }
    out.push('\n');
    out
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DeliveredRoster {
    peers: Vec<(Uuid, String)>,
}

impl DeliveredRoster {
    fn of(peers: &[&RosterEntryDto]) -> Self {
        Self {
            peers: peers
                .iter()
                .map(|p| (p.session_id, peer_label(p)))
                .collect(),
        }
    }

    pub fn len(&self) -> usize {
        self.peers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.peers.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterUpdate {
    pub text: String,
    pub delivered: DeliveredRoster,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RosterDelivery {
    Full(RosterUpdate),
    Changes(RosterUpdate),
    Unchanged,
}

impl RosterDelivery {
    pub fn update(&self) -> Option<&RosterUpdate> {
        match self {
            Self::Full(update) | Self::Changes(update) => Some(update),
            Self::Unchanged => None,
        }
    }

    pub fn is_full(&self) -> bool {
        matches!(self, Self::Full(_))
    }
}

fn changes_text(joined: &[&RosterEntryDto], left: &[(Uuid, String)]) -> String {
    let mut out = String::from("Workspace roster changes since your last roster:\n");
    if !joined.is_empty() {
        out.push_str("Joined:\n");
        for peer in joined {
            out.push_str(&peer_line(peer));
        }
    }
    if !left.is_empty() {
        let labels: Vec<&str> = left.iter().map(|(_, label)| label.as_str()).collect();
        out.push_str(&format!("Left: {}\n", labels.join(", ")));
    }
    out
}

pub fn current_roster(roster: &[RosterEntryDto], now: DateTime<Utc>) -> DeliveredRoster {
    DeliveredRoster::of(shown_peers(&ranked_peers(roster, now)))
}

pub fn next_roster_delivery(
    previous: Option<&DeliveredRoster>,
    roster: &[RosterEntryDto],
    now: DateTime<Utc>,
) -> RosterDelivery {
    let ranked = ranked_peers(roster, now);
    let Some(previous) = previous else {
        return RosterDelivery::Full(RosterUpdate {
            text: peers_section(roster, now),
            delivered: DeliveredRoster::of(shown_peers(&ranked)),
        });
    };
    let listed: HashSet<Uuid> = ranked.iter().map(|p| p.session_id).collect();
    let (kept, left): (Vec<_>, Vec<_>) = previous
        .peers
        .iter()
        .cloned()
        .partition(|(id, _)| listed.contains(id));
    let known: HashSet<Uuid> = previous.peers.iter().map(|(id, _)| *id).collect();
    let joined: Vec<&RosterEntryDto> = ranked
        .iter()
        .copied()
        .filter(|p| !known.contains(&p.session_id))
        .take(ROSTER_PEER_LIMIT.saturating_sub(kept.len()))
        .collect();
    if joined.is_empty() && left.is_empty() {
        return RosterDelivery::Unchanged;
    }
    let text = changes_text(&joined, &left);
    let mut peers = kept;
    peers.extend(DeliveredRoster::of(&joined).peers);
    RosterDelivery::Changes(RosterUpdate {
        text,
        delivered: DeliveredRoster { peers },
    })
}

#[cfg(test)]
#[path = "peers_tests.rs"]
mod peers_tests;
