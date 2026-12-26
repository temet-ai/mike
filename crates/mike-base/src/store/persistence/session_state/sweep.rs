use chrono::{DateTime, Duration, Utc};

use super::record::end_guarded;
use crate::session_state::EndReason;
use crate::session_state::kind::{KindEvidence, LaunchSeat, SeatRole, classify};
use crate::session_state::lifecycle::LAPSED_AFTER_HOURS;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SWEEP_BATCH: i64 = 500;
pub const SWEEP_STATEMENTS: usize = 20;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SweepPass {
    pub lapsed: u64,
    pub lapse_statements: usize,
    pub kinds_filled: u64,
    pub kind_statements: usize,
    pub kinds_given_back: u64,
    pub launchers_filled: u64,
    pub launcher_statements: usize,
    pub turns_taken_back: u64,
}

impl SweepPass {
    pub fn changed(&self) -> bool {
        self.lapsed > 0
            || self.kinds_filled > 0
            || self.kinds_given_back > 0
            || self.launchers_filled > 0
            || self.turns_taken_back > 0
    }
}

struct KindCandidate {
    id: i64,
    cwd: Option<String>,
    launched: bool,
    run_id: Option<String>,
    seat: Option<String>,
    template_id: Option<i64>,
    wright: bool,
}

#[derive(Default)]
struct KindWrites {
    ids: Vec<i64>,
    kinds: Vec<String>,
    rules: Vec<String>,
    seat_roles: Vec<Option<String>>,
}

impl KindWrites {
    fn of(candidates: &[KindCandidate]) -> Self {
        let mut writes = KindWrites::default();
        for candidate in candidates {
            let evidence = KindEvidence {
                launch: candidate.launched.then(|| {
                    LaunchSeat::of(candidate.run_id.as_deref(), candidate.seat.as_deref())
                }),
                wright: candidate.wright,
                cwd: candidate.cwd.clone(),
                ..KindEvidence::default()
            };
            let (kind, rule) = classify(&evidence);
            let seat_role = candidate
                .launched
                .then(|| SeatRole::of(candidate.seat.as_deref(), candidate.template_id));
            writes.ids.push(candidate.id);
            writes.kinds.push(kind.as_str().to_owned());
            writes.rules.push(rule.as_str().to_owned());
            writes
                .seat_roles
                .push(seat_role.map(|role| role.as_str().to_owned()));
        }
        writes
    }
}

const LATE_ORIGIN_DAYS: i64 = 2;

pub fn lapse_cutoff(now: DateTime<Utc>) -> DateTime<Utc> {
    now - Duration::hours(LAPSED_AFTER_HOURS)
}

impl PersistHandle {
    pub async fn sweep_session_state(&self) -> Result<SweepPass, PersistError> {
        let (lapsed, lapse_statements) = self.end_lapsed_sessions().await?;
        let (kinds_filled, kind_statements) = self.fill_pending_kinds().await?;
        let kinds_given_back = self.give_back_typed_sessions().await?;
        let (launchers_filled, launcher_statements) = self.fill_pending_launchers().await?;
        let now = Utc::now();
        let late = self
            .operator_turns_a_program_typed((now - Duration::days(LATE_ORIGIN_DAYS), now), &[])
            .await?;
        let turns_taken_back = self.take_back_program_turns(&late).await?.len() as u64;
        Ok(SweepPass {
            lapsed,
            lapse_statements,
            kinds_filled,
            kind_statements,
            kinds_given_back,
            launchers_filled,
            launcher_statements,
            turns_taken_back,
        })
    }

    pub async fn end_lapsed_sessions(&self) -> Result<(u64, usize), PersistError> {
        let mut ended = 0;
        for statement in 1..=SWEEP_STATEMENTS {
            let (selected, batch_ended) = self.end_lapsed_batch().await?;
            ended += batch_ended;
            if selected < SWEEP_BATCH as usize {
                return Ok((ended, statement));
            }
        }
        Ok((ended, SWEEP_STATEMENTS))
    }

    async fn end_lapsed_batch(&self) -> Result<(usize, u64), PersistError> {
        crate::metrics::time_db("session_state_end_lapsed", async move {
            let mut tx = self.pool.begin().await?;
            let cutoff = sqlx::query_scalar!(r#"SELECT now() AS "now!""#)
                .fetch_one(&mut *tx)
                .await
                .map(lapse_cutoff)?;
            let candidates = sqlx::query_scalar!(
                "SELECT s.id
                   FROM sessions.sessions s
                   JOIN sessions.session_lifecycle l ON l.session_id = s.id
                  WHERE s.last_seen < $1
                    AND l.ended_at IS NULL
                    AND l.last_active_at < $1
                  ORDER BY s.id
                  LIMIT $2",
                cutoff,
                SWEEP_BATCH,
            )
            .fetch_all(&mut *tx)
            .await?;
            let ends: Vec<(i64, EndReason)> = candidates
                .iter()
                .map(|id| (*id, EndReason::Lapsed))
                .collect();
            let ended = end_guarded(&mut tx, &ends, Some(cutoff)).await?;
            tx.commit().await?;
            Ok((candidates.len(), ended.len() as u64))
        })
        .await
    }

    pub async fn give_back_typed_sessions(&self) -> Result<u64, PersistError> {
        crate::metrics::time_db("session_state_give_back_typed", async move {
            let given_back =
                sqlx::query_file!("src/store/persistence/session_state/kinds_given_back.sql")
                    .execute(&self.pool)
                    .await?;
            Ok(given_back.rows_affected())
        })
        .await
    }

    pub async fn fill_pending_kinds(&self) -> Result<(u64, usize), PersistError> {
        let mut filled = 0;
        for statement in 1..=SWEEP_STATEMENTS {
            let written = self.fill_kind_batch().await?;
            filled += written;
            if written < SWEEP_BATCH as u64 {
                return Ok((filled, statement));
            }
        }
        Ok((filled, SWEEP_STATEMENTS))
    }

    async fn fill_kind_batch(&self) -> Result<u64, PersistError> {
        crate::metrics::time_db("session_state_fill_kinds", async move {
            let candidates = sqlx::query_file_as!(
                KindCandidate,
                "src/store/persistence/session_state/kind_candidates.sql",
                SWEEP_BATCH,
            )
            .fetch_all(&self.pool)
            .await?;
            if candidates.is_empty() {
                return Ok(0);
            }
            let writes = KindWrites::of(&candidates);
            let written = sqlx::query!(
                "UPDATE sessions.sessions s
                    SET kind = u.kind,
                        kind_rule = u.rule,
                        seat_role = coalesce(s.seat_role, u.seat_role)
                   FROM unnest($1::bigint[], $2::text[], $3::text[], $4::text[])
                        AS u(id, kind, rule, seat_role)
                  WHERE s.id = u.id
                    AND sessions.kind_rule_supersedes(u.rule, s.kind_rule)",
                &writes.ids,
                &writes.kinds,
                &writes.rules,
                &writes.seat_roles as &[Option<String>],
            )
            .execute(&self.pool)
            .await?;
            Ok(written.rows_affected())
        })
        .await
    }
}
