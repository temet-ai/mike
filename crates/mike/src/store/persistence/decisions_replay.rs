use chrono::{DateTime, Utc};

use super::PersistError;

#[derive(Debug, Clone, PartialEq)]
pub struct TurnJudgeItem {
    pub turn_id: i64,
    pub session_id: i64,
    pub closed_at: DateTime<Utc>,
    pub outcome: String,
    pub gold_reaction: Option<String>,
    pub gold_delivery: Option<String>,
    pub live_reaction: Option<String>,
    pub live_delivery: Option<String>,
    pub live_legacy_label: Option<String>,
    pub live_confidence: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CorrectionItem {
    pub entry_id: i64,
    pub session_id: i64,
    pub request_id: i64,
    pub kind: String,
    pub keyword_kind: Option<String>,
    pub content: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgeTexts {
    pub turn_id: i64,
    pub run_together: String,
    pub apart: String,
}

impl crate::store::persistence::web_repo::WebDb<'_> {
    pub async fn judge_texts(self, turn_ids: &[i64]) -> Result<Vec<JudgeTexts>, PersistError> {
        crate::metrics::time_db("judge_texts", async move {
            Ok(sqlx::query_as!(
                JudgeTexts,
                r#"SELECT r.operator_turn_id AS "turn_id!",
                          string_agg(b.content, '' ORDER BY b.request_id, b.seq_ord)
                              AS "run_together!",
                          string_agg(b.content, E'\n\n' ORDER BY b.request_id, b.seq_ord)
                              FILTER (WHERE b.content ~ '\S') AS "apart!"
                     FROM requests.requests r
                     JOIN requests.turn_origins o ON o.id = r.turn_origin_id
                     JOIN responses.stream_blocks b ON b.request_id = r.id
                     JOIN responses.stream_block_types bt ON bt.id = b.block_type_id
                    WHERE r.operator_turn_id = ANY($1)
                      AND bt.code = 'text'
                      AND o.code NOT LIKE '%sidecar'
                    GROUP BY r.operator_turn_id
                   HAVING bool_or(b.content ~ '\S')"#,
                turn_ids,
            )
            .fetch_all(self.pool())
            .await?)
        })
        .await
    }

    pub async fn replay_turn_judge_items(
        self,
        since: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<TurnJudgeItem>, PersistError> {
        crate::metrics::time_db("replay_turn_judge_items", async move {
            Ok(sqlx::query_as!(
                TurnJudgeItem,
                r#"WITH gold AS (
                       SELECT DISTINCT ON (l.subject_id, l.axis)
                              l.subject_id AS turn_id, l.axis, l.label
                         FROM eval.labels_as_of('infinity'::timestamptz) l
                        WHERE l.subject_kind = 'turn' AND l.tier = 'gold'
                          AND l.axis IN ('reaction', 'delivery')
                        ORDER BY l.subject_id, l.axis, l.created_at DESC, l.id DESC
                   ),
                   axes AS (
                       SELECT g.turn_id,
                              max(g.label) FILTER (WHERE g.axis = 'reaction') AS reaction,
                              max(g.label) FILTER (WHERE g.axis = 'delivery') AS delivery
                         FROM gold g
                        GROUP BY g.turn_id
                   )
                   SELECT t.id AS "turn_id!", t.session_id AS "session_id!",
                          t.closed_at AS "closed_at!", o.code AS "outcome!",
                          a.reaction AS gold_reaction, a.delivery AS gold_delivery,
                          v.reaction AS live_reaction, v.delivery AS live_delivery,
                          v.legacy_label AS live_legacy_label, v.confidence AS "live_confidence?"
                     FROM memory.operator_turns t
                     JOIN memory.turn_outcomes o ON o.id = t.outcome_id
                     JOIN axes a ON a.turn_id = t.id
                     LEFT JOIN LATERAL (
                         SELECT x.reaction, x.delivery, x.legacy_label, x.confidence
                           FROM memory.turn_verdicts x
                          WHERE x.operator_turn_id = t.id AND x.mode = 'live'
                          ORDER BY x.created_at DESC, x.id DESC
                          LIMIT 1
                     ) v ON true
                    WHERE t.closed_at IS NOT NULL
                      AND t.closed_at >= $1
                    ORDER BY t.id DESC
                    LIMIT $2"#,
                since,
                limit,
            )
            .fetch_all(self.pool())
            .await?)
        })
        .await
    }

    pub async fn replay_correction_items(
        self,
        since: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<CorrectionItem>, PersistError> {
        crate::metrics::time_db("replay_correction_items", async move {
            Ok(sqlx::query_as!(
                CorrectionItem,
                r#"SELECT e.id AS "entry_id!", e.session_id AS "session_id!",
                          e.request_id AS "request_id!", e.kind AS "kind!", e.keyword_kind,
                          e.content AS "content!", e.created_at AS "created_at!"
                     FROM memory.ask_ledger_entries e
                    WHERE e.kind_source = 'operator'
                      AND e.kind IN ('correction', 'clarification')
                      AND e.request_id IS NOT NULL
                      AND e.created_at >= $1
                    ORDER BY e.id DESC
                    LIMIT $2"#,
                since,
                limit,
            )
            .fetch_all(self.pool())
            .await?)
        })
        .await
    }
}
