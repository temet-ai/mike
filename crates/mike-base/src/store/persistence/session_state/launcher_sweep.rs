use super::sweep::{SWEEP_BATCH, SWEEP_STATEMENTS};
use crate::session_state::kind::KindRule;
use crate::session_state::origin::{
    LaunchRow, OriginEvidence, WrightRun, classify, entrypoint_of_kind_rule,
};
use crate::store::persistence::{PersistError, PersistHandle};

struct LauncherCandidate {
    id: i64,
    cwd: Option<String>,
    kind_rule: Option<String>,
    launch_id: Option<i64>,
    run_id: Option<String>,
    seat: Option<String>,
    wright_run_id: Option<i64>,
    wright_mode: Option<String>,
}

impl LauncherCandidate {
    fn evidence(&self) -> OriginEvidence {
        let kind_rule = self.kind_rule.as_deref().and_then(KindRule::parse);
        OriginEvidence {
            launch: self.launch_id.map(|launch_id| LaunchRow {
                launch_id: Some(launch_id),
                run_id: self.run_id.clone(),
                seat: self.seat.clone(),
            }),
            wright: self
                .wright_run_id
                .zip(self.wright_mode.clone())
                .map(|(run_id, mode)| WrightRun { run_id, mode }),
            cwd: self.cwd.clone(),
            entrypoint: entrypoint_of_kind_rule(kind_rule),
            ..OriginEvidence::default()
        }
    }
}

#[derive(Default)]
struct LauncherWrites {
    ids: Vec<i64>,
    launchers: Vec<String>,
    rules: Vec<String>,
    launched_for: Vec<Option<serde_json::Value>>,
}

impl LauncherWrites {
    fn of(candidates: &[LauncherCandidate]) -> Self {
        let mut writes = LauncherWrites::default();
        for candidate in candidates {
            let Some((launcher, launched_for, rule)) = classify(&candidate.evidence()) else {
                continue;
            };
            writes.ids.push(candidate.id);
            writes.launchers.push(launcher.as_str().to_owned());
            writes.rules.push(rule.as_str().to_owned());
            writes.launched_for.push(launched_for.to_stored());
        }
        writes
    }
}

impl PersistHandle {
    pub async fn fill_pending_launchers(&self) -> Result<(u64, usize), PersistError> {
        let mut filled = 0;
        let mut below = i64::MAX;
        for statement in 1..=SWEEP_STATEMENTS {
            let (written, oldest) = self.fill_launcher_batch(below).await?;
            filled += written;
            let Some(oldest) = oldest else {
                return Ok((filled, statement));
            };
            below = oldest;
        }
        Ok((filled, SWEEP_STATEMENTS))
    }

    async fn fill_launcher_batch(&self, below: i64) -> Result<(u64, Option<i64>), PersistError> {
        crate::metrics::time_db("session_state_fill_launchers", async move {
            let candidates = sqlx::query_file_as!(
                LauncherCandidate,
                "src/store/persistence/session_state/launcher_candidates.sql",
                SWEEP_BATCH,
                below,
            )
            .fetch_all(&self.pool)
            .await?;
            let more = candidates.len() == SWEEP_BATCH as usize;
            let oldest = candidates.last().filter(|_| more).map(|last| last.id);
            let writes = LauncherWrites::of(&candidates);
            if writes.ids.is_empty() {
                return Ok((0, oldest));
            }
            let written = sqlx::query!(
                "UPDATE sessions.sessions s
                    SET launcher = u.launcher,
                        launcher_rule = u.rule,
                        launched_for = u.launched_for
                   FROM unnest($1::bigint[], $2::text[], $3::text[], $4::jsonb[])
                        AS u(id, launcher, rule, launched_for)
                  WHERE s.id = u.id
                    AND sessions.launcher_rule_supersedes(u.rule, s.launcher_rule)",
                &writes.ids,
                &writes.launchers,
                &writes.rules,
                &writes.launched_for as &[Option<serde_json::Value>],
            )
            .execute(&self.pool)
            .await?;
            Ok((written.rows_affected(), oldest))
        })
        .await
    }
}
