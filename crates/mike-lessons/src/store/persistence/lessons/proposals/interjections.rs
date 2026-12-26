use chrono::{DateTime, Utc};

use super::{CorrectionCandidate, ProposalSource};
use crate::session_state::interjection::{program_codes, stage_key};
use crate::session_state::{LaunchedFor, Launcher};
use crate::steerer::correction_classifier::STAGE_CORRECTION_AT;
use crate::store::persistence::PersistError;

const MIN_PROBABILITY: f32 = STAGE_CORRECTION_AT as f32;

#[derive(Debug, sqlx::FromRow)]
struct Said {
    id: i64,
    text: String,
    probability: f32,
    session_id: i64,
    launcher: Option<String>,
    launched_for: Option<serde_json::Value>,
    operator_turn_id: i64,
    project_id: i64,
    user_prompt: Option<String>,
    final_assistant_text: Option<String>,
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn select_interjection_candidates(
        self,
        since: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<CorrectionCandidate>, PersistError> {
        crate::metrics::time_db("select_interjection_candidates", async move {
            let rows: Vec<Said> = sqlx::query_as(
                r#"SELECT i.id, i.text, i.probability, i.session_id,
                          s.launcher, s.launched_for,
                          prior.id AS operator_turn_id, s.project_id,
                          prior.user_prompt, prior.final_assistant_text
                     FROM memory.interjection_kinds_v i
                     JOIN sessions.sessions s ON s.id = i.session_id
                    CROSS JOIN LATERAL (
                          SELECT t.id, t.user_prompt, t.final_assistant_text, t.closed_at
                            FROM memory.operator_turns t
                           WHERE t.session_id = i.session_id
                             AND t.start_request_id < i.request_id
                           ORDER BY (t.opened_by IS NULL OR t.opened_by IN ('operator', 'launcher')) DESC,
                                    t.start_request_id DESC
                           LIMIT 1) prior
                    WHERE i.created_at >= $1
                      AND i.kind = 'stage_correction'
                      AND i.refuted_by IS NULL
                      AND i.probability >= $3
                      AND s.launcher = ANY($4)
                      AND s.project_id <> projects.sentinel_id()
                      AND COALESCE(NULLIF(btrim(s.launched_for ->> 'role'), ''),
                                   NULLIF(btrim(s.launched_for ->> 'stage'), '')) IS NOT NULL
                      AND prior.closed_at IS NOT NULL
                      AND NOT EXISTS (SELECT 1 FROM memory.lesson_proposal_evidence e
                                       WHERE e.interjection_id = i.id)
                      AND NOT EXISTS (SELECT 1 FROM memory.lesson_proposal_jobs j
                                       WHERE j.interjection_id = i.id)
                    ORDER BY i.created_at, i.id
                    LIMIT $2"#,
            )
            .bind(since)
            .bind(limit)
            .bind(MIN_PROBABILITY)
            .bind(program_codes())
            .fetch_all(&self.pool)
            .await?;
            Ok(rows
                .into_iter()
                .filter_map(|row| {
                    let launcher = row.launcher.as_deref().and_then(Launcher::parse);
                    let launched_for = LaunchedFor::of_stored(row.launched_for.as_ref());
                    let stage_role = stage_key(launcher, &launched_for)?;
                    Some(CorrectionCandidate {
                        rationale: format!("The operator corrected how stage {stage_role} works"),
                        source: ProposalSource::Interjection {
                            id: row.id,
                            stage_role,
                        },
                        operator_turn_id: row.operator_turn_id,
                        session_id: row.session_id,
                        project_id: row.project_id,
                        confidence: row.probability,
                        unmet_ask: String::new(),
                        user_prompt: row.user_prompt,
                        final_assistant_text: row.final_assistant_text,
                        correcting_message: Some(row.text),
                    })
                })
                .collect())
        })
        .await
    }
}
