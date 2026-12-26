use std::collections::HashSet;

use chrono::{DateTime, Utc};

use super::BuildConfig;
use super::assemble::{Derived, FreshSources, RowInputs, assemble_row};
use super::load_step::{Fresh, Loaded, max_request_id, needs_fresh};
use super::resolve::{ResolveContext, TurnRow, resolve_selective};
use super::session_class::{
    LaneSummary, LaunchFacts, SessionClassInput, is_held_for_a_probe, kind_evidence,
    probe_candidate,
};
use crate::dossier::probe_point::Candidate;
use crate::session_state::kind::{KindRule, classify};
use crate::store::persistence::session_state::StoredKind;
use crate::store::persistence::turn_facts::{SessionRecord, TurnFactsRow, TurnRecord};
use crate::wire::genuine::PromptKind;
use crate::wire::genuine::stream::{StreamMessage, effective_kinds};

pub struct SessionRows {
    pub rows: Vec<TurnFactsRow>,
    pub skipped_stale: u64,
    pub found_kind: Option<StoredKind>,
}

pub fn found_kind(
    loaded: &Loaded,
    record: &SessionRecord,
    stream: &[StreamMessage],
    now: DateTime<Utc>,
) -> StoredKind {
    let (kind, rule) = classify(&kind_evidence(&class_input(loaded, record, stream, now)));
    StoredKind { kind, rule }
}

pub fn effective_kind(record: &SessionRecord, found: StoredKind) -> StoredKind {
    StoredKind::after(
        StoredKind::of(record.kind.as_deref(), record.kind_rule.as_deref()),
        found,
    )
}

fn turn_rows(turns: &[&TurnRecord]) -> Vec<TurnRow> {
    turns
        .iter()
        .map(|turn| TurnRow {
            turn_id: turn.turn_id,
            start_request_id: turn.start_request_id,
            created_at: turn.created_at,
            closed_at: turn.closed_at,
            opened_by: turn.opened_by.clone(),
        })
        .collect()
}

fn later_genuine_turn_id(stream: &[StreamMessage], now: DateTime<Utc>) -> Option<i64> {
    let effective = effective_kinds(stream, now);
    stream
        .iter()
        .zip(effective)
        .filter(|(message, effective)| {
            message.turn_id.is_some()
                && effective.is_some_and(|effective| effective.kind == PromptKind::Genuine)
        })
        .nth(1)
        .and_then(|(message, _)| message.turn_id)
}

fn class_input(
    loaded: &Loaded,
    record: &SessionRecord,
    stream: &[StreamMessage],
    now: DateTime<Utc>,
) -> SessionClassInput {
    SessionClassInput {
        probe_verdict: loaded.probe_verdicts.on(record.session_id),
        is_template_session: record.is_template_session,
        launches: serde_json::from_value::<Vec<LaunchFacts>>(record.launches.clone())
            .unwrap_or_default(),
        project_path: record.project_path.clone(),
        cwd: record.cwd.clone(),
        flow: record.flow,
        first_prompt: record.first_prompt.clone(),
        lanes: LaneSummary {
            primary_without_agent_id: record.primary_without_agent_id,
            agent_id_requests: record.agent_id_requests,
            workflow_agent_requests: record.workflow_agent_requests,
        },
        later_genuine_turn_id: later_genuine_turn_id(stream, now),
        work: loaded.work.get(&record.session_id).cloned(),
        stored_rule: record.kind_rule.as_deref().and_then(KindRule::parse),
    }
}

pub fn probe_questions(loaded: &Loaded, session_ids: &[i64], now: DateTime<Utc>) -> Vec<i64> {
    let empty = Vec::new();
    session_ids
        .iter()
        .copied()
        .filter(|session_id| {
            loaded.sessions.get(session_id).is_some_and(|record| {
                let stream = loaded.streams.get(session_id).unwrap_or(&empty);
                let input = class_input(loaded, record, stream, now);
                is_held_for_a_probe(&input) || probe_candidate(&input).is_some()
            })
        })
        .collect()
}

fn probe_origin(record: &SessionRecord) -> &'static str {
    if record.launches.as_array().is_some_and(|l| !l.is_empty()) {
        "mike_launch"
    } else {
        "direct"
    }
}

pub fn probe_candidates(
    loaded: &Loaded,
    session_ids: &[i64],
    now: DateTime<Utc>,
) -> Vec<Candidate> {
    let empty = Vec::new();
    session_ids
        .iter()
        .filter_map(|session_id| {
            let record = loaded.sessions.get(session_id)?;
            let stream = loaded.streams.get(session_id).unwrap_or(&empty);
            let input = class_input(loaded, record, stream, now);
            let reason = probe_candidate(&input)?;
            Some(Candidate {
                session_id: *session_id,
                first_prompt: input.first_prompt?,
                project_path: input.project_path,
                folder: input.cwd,
                origin: probe_origin(record),
                turn_count: loaded
                    .turns
                    .iter()
                    .filter(|turn| turn.session_id == *session_id)
                    .count(),
                reason,
                work: input.work.unwrap_or_default(),
            })
        })
        .collect()
}

fn derived_for(loaded: &Loaded, fresh: &Fresh, turn: &TurnRecord) -> Option<Derived> {
    let existing = loaded.existing.get(&turn.turn_id);
    if !needs_fresh(loaded, turn) {
        return existing.map(Derived::from_existing);
    }
    let text = fresh.text.get(&turn.turn_id)?;
    let stop = fresh.stop.get(&turn.turn_id)?;
    if !text.consistent {
        return None;
    }
    let uses: Vec<_> = fresh
        .uses
        .get(&turn.turn_id)
        .map(|records| records.iter().collect())
        .unwrap_or_default();
    let final_text = fresh
        .final_text
        .get(&turn.turn_id)
        .map_or("", String::as_str);
    Some(Derived::from_fresh(&FreshSources {
        text,
        stop,
        uses: &uses,
        final_text,
        closed_at: turn.closed_at,
        max_request_id: max_request_id(loaded, turn),
    }))
}

pub fn build_session_rows(
    loaded: &Loaded,
    fresh: &Fresh,
    session_id: i64,
    now: DateTime<Utc>,
    cfg: &BuildConfig,
) -> SessionRows {
    let mut out = SessionRows {
        rows: Vec::new(),
        skipped_stale: 0,
        found_kind: None,
    };
    let Some(record) = loaded.sessions.get(&session_id) else {
        return out;
    };
    let turns: Vec<&TurnRecord> = loaded
        .turns
        .iter()
        .filter(|turn| turn.session_id == session_id && turn.closed_at.is_some())
        .collect();
    let empty = Vec::new();
    let stream = loaded.streams.get(&session_id).unwrap_or(&empty);
    let ctx = ResolveContext {
        stream,
        last_seen: record.last_seen,
        now,
        settle: cfg.settle,
        links: &loaded.links,
    };
    let new_rows: HashSet<i64> = turns
        .iter()
        .filter(|turn| !loaded.existing.contains_key(&turn.turn_id))
        .map(|turn| turn.turn_id)
        .collect();
    let resolved = resolve_selective(&ctx, &turn_rows(&turns), &new_rows);
    let found = found_kind(loaded, record, stream, now);
    out.found_kind = Some(found);
    let kind = effective_kind(record, found);
    for turn in &turns {
        let Some(turn_resolved) = resolved.iter().find(|r| r.turn_id == turn.turn_id) else {
            continue;
        };
        let Some(derived) = derived_for(loaded, fresh, turn) else {
            tracing::warn!(
                turn_id = turn.turn_id,
                session_id,
                "turn facts skipped: the turn's captured sources are not yet consistent"
            );
            out.skipped_stale += 1;
            continue;
        };
        out.rows.push(assemble_row(&RowInputs {
            turn,
            resolved: turn_resolved,
            existing: loaded.existing.get(&turn.turn_id),
            derived,
            kind,
            now,
        }));
    }
    out
}
