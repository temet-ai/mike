use super::super::PersistError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionKindRow {
    pub kind: Option<String>,
    pub kind_rule: Option<String>,
    pub legacy_class: Option<String>,
    pub launch_id: Option<i64>,
    pub run_id: Option<String>,
    pub seat: Option<String>,
    pub template_id: Option<i64>,
    pub fork: bool,
    pub role: Option<String>,
}

impl crate::store::persistence::dossier_repo::DossierDb<'_> {
    pub async fn session_kind_row(
        self,
        session_id: i64,
    ) -> Result<Option<SessionKindRow>, PersistError> {
        crate::metrics::time_db("session_kind_row", async move {
            Ok(sqlx::query_as!(
                SessionKindRow,
                r#"SELECT s.kind, s.kind_rule,
                          lc.session_class AS "legacy_class?",
                          la.id AS "launch_id?", la.run_id AS "run_id?", la.seat AS "seat?",
                          la.template_id AS "template_id?",
                          COALESCE(la.claude_args @> '["--fork-session"]'::jsonb, false)
                              AS "fork!",
                          g.role AS "role?"
                     FROM sessions.sessions s
                     LEFT JOIN sessions.session_goals g ON g.session_id = s.id
                     LEFT JOIN LATERAL (
                          SELECT l.id, l.run_id, l.seat, l.template_id, l.claude_args
                            FROM launch.launches l
                           WHERE l.session_uuid = s.session_uuid
                           ORDER BY l.created_at DESC, l.id DESC
                           LIMIT 1
                     ) la ON TRUE
                     LEFT JOIN LATERAL (
                          SELECT tf.session_class
                            FROM memory.turn_facts tf
                           WHERE tf.session_id = s.id
                           ORDER BY tf.operator_turn_id DESC
                           LIMIT 1
                     ) lc ON TRUE
                    WHERE s.id = $1"#,
                session_id,
            )
            .fetch_optional(&self.pool)
            .await?)
        })
        .await
    }
}
