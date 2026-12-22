use sqlx::PgConnection;
use uuid::Uuid;

use crate::session_state::identity::{FirstSight, WRIGHT_PERMISSION_MODE, permission_mode_of_args};
use crate::session_state::kind::{
    Entrypoint, KindEvidence, KindRule, LaunchSeat, SeatRole, SessionKind, classify,
};
use crate::session_state::origin::{
    self, LaunchRow, LaunchedFor, Launcher, OriginEvidence, OriginRule, WrightRun,
};
use crate::store::persistence::PersistError;
use crate::store::persistence::session_parent::scratchpad_parent_session;
use crate::store::persistence::session_tree::{Admission, SightedVia, Sighting};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdmittedFacts {
    pub cwd: Option<String>,
    pub kind_rule: Option<String>,
    pub launcher_rule: Option<String>,
    pub seat_role: Option<String>,
    pub client: Option<String>,
    pub client_version: Option<String>,
    pub permission_mode: Option<String>,
    pub parent_session_id: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchEvidence {
    pub launched: bool,
    pub launch_id: Option<i64>,
    pub run_id: Option<String>,
    pub seat: Option<String>,
    pub template_id: Option<i64>,
    pub claude_args: Option<serde_json::Value>,
    pub wright: bool,
    pub wright_run_id: Option<i64>,
    pub wright_mode: Option<String>,
}

impl LaunchEvidence {
    fn launch_row(&self) -> Option<LaunchRow> {
        self.launched.then(|| LaunchRow {
            launch_id: self.launch_id,
            run_id: self.run_id.clone(),
            seat: self.seat.clone(),
        })
    }

    fn wright_run(&self) -> Option<WrightRun> {
        Some(WrightRun {
            run_id: self.wright_run_id?,
            mode: self.wright_mode.clone()?,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FactWrite {
    pub kind: Option<(SessionKind, KindRule)>,
    pub origin: Option<(Launcher, LaunchedFor, OriginRule)>,
    pub seat_role: Option<SeatRole>,
    pub client: Option<String>,
    pub client_version: Option<String>,
    pub permission_mode: Option<String>,
    pub parent: Option<Uuid>,
    pub first_context: bool,
}

impl FactWrite {
    fn writes_anything(&self) -> bool {
        self.first_context
            || self.kind.is_some()
            || self.origin.is_some()
            || self.seat_role.is_some()
            || self.client.is_some()
            || self.client_version.is_some()
            || self.permission_mode.is_some()
            || self.parent.is_some()
    }
}

fn reads_launch(created: bool, facts: &AdmittedFacts) -> bool {
    kind_reads_launch(created, facts) || facts.launcher_rule.is_none()
}

fn kind_reads_launch(created: bool, facts: &AdmittedFacts) -> bool {
    created || facts.kind_rule.is_none()
}

fn reads_body(created: bool, stored_rule: Option<KindRule>) -> bool {
    created || stored_rule.is_none_or(|rule| rule.rank() < KindRule::EntrypointCli.rank())
}

fn evidence(
    sighting: &Sighting,
    first: &FirstSight,
    launch: Option<&LaunchEvidence>,
) -> KindEvidence {
    KindEvidence {
        launch: launch
            .filter(|l| l.launched)
            .map(|l| LaunchSeat::of(l.run_id.as_deref(), l.seat.as_deref())),
        wright: launch.is_some_and(|l| l.wright),
        codex: sighting.via == SightedVia::Runtime,
        cwd: sighting.cwd.clone(),
        entrypoint: first.entrypoint.as_deref().and_then(Entrypoint::of),
        flow: sighting.admits,
        ..KindEvidence::default()
    }
}

fn origin(
    facts: &AdmittedFacts,
    session: Uuid,
    first: &FirstSight,
    launch: Option<&LaunchEvidence>,
) -> Option<(Launcher, LaunchedFor, OriginRule)> {
    let stored = facts.launcher_rule.as_deref().and_then(OriginRule::parse);
    if !OriginRule::Header.supersedes(stored) {
        return None;
    }
    let header = first.origin_header.as_deref();
    origin::classify(&OriginEvidence {
        header: header.and_then(|value| origin::parse_header(value, session)),
        launch: launch.and_then(LaunchEvidence::launch_row),
        wright: launch.and_then(LaunchEvidence::wright_run),
        cwd: facts.cwd.clone(),
        first_prompt: first.first_prompt.clone(),
        entrypoint: first.entrypoint.as_deref().and_then(Entrypoint::of),
    })
    .filter(|(_, _, rule)| rule.supersedes(stored))
}

fn missing<T: Clone>(stored: Option<&T>, found: Option<&T>) -> Option<T> {
    stored.is_none().then(|| found.cloned()).flatten()
}

fn parent_of(sighting: &Sighting, read: bool) -> Option<Uuid> {
    let scratchpad = || {
        read.then(|| sighting.cwd.as_deref().and_then(scratchpad_parent_session))
            .flatten()
    };
    sighting
        .first
        .parent_hint
        .or_else(scratchpad)
        .filter(|parent| *parent != sighting.session_uuid)
}

fn permission_mode(first: &FirstSight, launch: Option<&LaunchEvidence>) -> Option<String> {
    first.permission_mode.clone().or_else(|| {
        let launch = launch?;
        launch
            .claude_args
            .as_ref()
            .and_then(permission_mode_of_args)
            .or_else(|| launch.wright.then(|| WRIGHT_PERMISSION_MODE.to_owned()))
    })
}

pub fn plan(
    created: bool,
    facts: &AdmittedFacts,
    sighting: &Sighting,
    launch: Option<&LaunchEvidence>,
) -> Option<FactWrite> {
    let stored_rule = facts.kind_rule.as_deref().and_then(KindRule::parse);
    let first = if reads_body(created, stored_rule) {
        sighting.first.with_body_facts()
    } else {
        sighting.first.clone()
    };
    let origin = origin(facts, sighting.session_uuid, &first, launch);
    let launch = launch.filter(|_| kind_reads_launch(created, facts));
    let (kind, rule) = classify(&evidence(sighting, &first, launch));
    let seat_role = launch
        .filter(|l| l.launched)
        .map(|l| SeatRole::of(l.seat.as_deref(), l.template_id));
    let write = FactWrite {
        kind: rule.supersedes(stored_rule).then_some((kind, rule)),
        origin,
        seat_role: facts.seat_role.is_none().then_some(seat_role).flatten(),
        client: missing(facts.client.as_ref(), first.client.as_ref()),
        client_version: missing(facts.client_version.as_ref(), first.client_version.as_ref()),
        permission_mode: missing(
            facts.permission_mode.as_ref(),
            permission_mode(&first, launch).as_ref(),
        ),
        parent: facts
            .parent_session_id
            .is_none()
            .then(|| parent_of(sighting, launch.is_some()))
            .flatten(),
        first_context: created,
    };
    write.writes_anything().then_some(write)
}

pub async fn apply(
    conn: &mut PgConnection,
    admission: &Admission,
    facts: &AdmittedFacts,
    sighting: &Sighting,
) -> Result<(), PersistError> {
    let launch = if reads_launch(admission.created, facts) {
        Some(read_launch(conn, sighting.session_uuid).await?)
    } else {
        None
    };
    let Some(write) = plan(admission.created, facts, sighting, launch.as_ref()) else {
        return Ok(());
    };
    write_facts(conn, admission.session_id, &write).await
}

async fn read_launch(
    conn: &mut PgConnection,
    session_uuid: Uuid,
) -> Result<LaunchEvidence, PersistError> {
    Ok(sqlx::query_as!(
        LaunchEvidence,
        r#"SELECT la.id IS NOT NULL AS "launched!",
                  la.id AS "launch_id?",
                  la.run_id AS "run_id?",
                  la.seat AS "seat?",
                  la.template_id AS "template_id?",
                  la.claude_args AS "claude_args?",
                  w.id IS NOT NULL AS "wright!",
                  w.id AS "wright_run_id?",
                  w.mode AS "wright_mode?"
             FROM (SELECT 1) AS one
             LEFT JOIN wright.investigations w ON w.session_uuid = $1
             LEFT JOIN LATERAL (
                  SELECT l.id, l.run_id, l.seat, l.template_id, l.claude_args
                    FROM launch.launches l
                   WHERE l.session_uuid = $1
                   ORDER BY l.created_at DESC, l.id DESC
                   LIMIT 1
             ) la ON TRUE"#,
        session_uuid,
    )
    .fetch_one(conn)
    .await?)
}

async fn write_facts(
    conn: &mut PgConnection,
    session_id: i64,
    write: &FactWrite,
) -> Result<(), PersistError> {
    let (launcher, launched_for, launcher_rule) = match &write.origin {
        Some((launcher, launched_for, rule)) => (
            Some(launcher.as_str()),
            launched_for.to_stored(),
            Some(rule.as_str()),
        ),
        None => (None, None, None),
    };
    sqlx::query!(
        "WITH facts AS (
             UPDATE sessions.sessions s
                SET kind = CASE WHEN $3::text IS NOT NULL
                                 AND sessions.kind_rule_supersedes($3, s.kind_rule)
                                THEN $2 ELSE s.kind END,
                    kind_rule = CASE WHEN $3::text IS NOT NULL
                                      AND sessions.kind_rule_supersedes($3, s.kind_rule)
                                     THEN $3 ELSE s.kind_rule END,
                    launcher = CASE WHEN $10::text IS NOT NULL
                                     AND sessions.launcher_rule_supersedes($12, s.launcher_rule)
                                    THEN $10 ELSE s.launcher END,
                    launched_for = CASE WHEN $10::text IS NOT NULL
                                         AND sessions.launcher_rule_supersedes($12, s.launcher_rule)
                                        THEN $11 ELSE s.launched_for END,
                    launcher_rule = CASE WHEN $10::text IS NOT NULL
                                          AND sessions.launcher_rule_supersedes($12, s.launcher_rule)
                                         THEN $12 ELSE s.launcher_rule END,
                    seat_role = coalesce(s.seat_role, $4),
                    client = coalesce(s.client, $5),
                    client_version = coalesce(s.client_version, $6),
                    permission_mode = coalesce(s.permission_mode, $7),
                    parent_session_id = coalesce(
                        s.parent_session_id,
                        (SELECT p.id FROM sessions.sessions p
                          WHERE p.session_uuid = $8 AND p.id <> s.id))
              WHERE s.id = $1
          RETURNING s.id, s.first_seen
         )
         INSERT INTO state.session_contexts (session_id, began_at, cause, reported_by)
         SELECT f.id, f.first_seen, 'first', 'first_sight'
           FROM facts f
          WHERE $9",
        session_id,
        write.kind.map(|(kind, _)| kind.as_str()),
        write.kind.map(|(_, rule)| rule.as_str()),
        write.seat_role.map(SeatRole::as_str),
        write.client.as_deref(),
        write.client_version.as_deref(),
        write.permission_mode.as_deref(),
        write.parent,
        write.first_context,
        launcher,
        launched_for,
        launcher_rule,
    )
    .execute(conn)
    .await?;
    Ok(())
}

#[cfg(test)]
#[path = "first_sight_tests.rs"]
mod first_sight_tests;
