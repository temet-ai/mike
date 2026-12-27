use chrono::{DateTime, Utc};

use crate::lesson_use::evidence::{
    Basis, Evidence, KeptBack, LeftOutCase, ReceiptRow, Rewrite, Supply,
};
use crate::store::persistence::PersistError;
use crate::store::persistence::lessons_repo::LessonsDb;

const SUPPLIES: &str = include_str!("selection_supplies.sql");
const RECEIPTS: &str = include_str!("selection_receipts.sql");
const KEPT_BACK: &str = include_str!("selection_kept_back.sql");
const REWRITES: &str = include_str!("selection_rewrites.sql");
const LEFT_OUT: &str = include_str!("selection_left_out.sql");
const EXCLUSIONS_IN_FORCE: &str = "SELECT coalesce(array_agg(x.id ORDER BY x.id), '{}')
                                     FROM eval.population_exclusions x
                                    WHERE x.withdrawn_at IS NULL";
const NEWEST_RECEIPT: &str = "SELECT greatest(
           (SELECT max(recorded_at) FROM decisions.lesson_receipt_log),
           (SELECT max(recorded_at) FROM decisions.lesson_candidate_receipts),
           (SELECT max(hand_checked_at) FROM memory.supplied_item_verdicts))";
const EVIDENCE_MARK: &str = "SELECT concat_ws('|',
           (SELECT concat(count(*), ',', max(recorded_at)) FROM decisions.lesson_receipt_log),
           (SELECT concat(count(*), ',', max(recorded_at)) FROM decisions.lesson_candidate_receipts),
           (SELECT concat(count(hand_verdict), ',', max(hand_checked_at))
              FROM memory.supplied_item_verdicts),
           (SELECT concat(count(*), ',', max(reserved_at)) FROM decisions.learning_reserved_groups),
           (SELECT concat(count(*), ',', max(id), ',', count(withdrawn_at), ',', max(withdrawn_at))
              FROM eval.population_exclusions),
           (SELECT concat(count(*), ',', sum(revision)) FROM memory.lessons WHERE revision > 1),
           (SELECT md5(string_agg(concat_ws(',', item_id, about_the_work, asked_situation, comes_up, known_at),
                                  ';' ORDER BY item_id))
              FROM decisions.lesson_readings))";
const REWORDED: &str = "SELECT id, revision FROM memory.lessons WHERE revision > 1";

impl LessonsDb<'_> {
    pub async fn selection_evidence(
        self,
        known_at: DateTime<Utc>,
        (embedder_key, model): (&str, &str),
    ) -> Result<Evidence, PersistError> {
        crate::metrics::time_db("selection_evidence", async move {
            let mut snapshot = self.pool().begin().await?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
                .execute(&mut *snapshot)
                .await?;
            let evidence = Evidence {
                supplies: sqlx::query_as::<_, Supply>(SUPPLIES)
                    .bind(known_at)
                    .bind(embedder_key)
                    .bind(model)
                    .fetch_all(&mut *snapshot)
                    .await?,
                receipts: sqlx::query_as::<_, ReceiptRow>(RECEIPTS)
                    .bind(known_at)
                    .fetch_all(&mut *snapshot)
                    .await?,
                kept_back: sqlx::query_as::<_, KeptBack>(KEPT_BACK)
                    .bind(known_at)
                    .fetch_all(&mut *snapshot)
                    .await?,
                rewrites: sqlx::query_as::<_, Rewrite>(REWRITES)
                    .bind(known_at)
                    .fetch_all(&mut *snapshot)
                    .await?,
                basis: Basis {
                    exclusions: sqlx::query_scalar(EXCLUSIONS_IN_FORCE)
                        .fetch_one(&mut *snapshot)
                        .await?,
                    reworded: sqlx::query_as(REWORDED).fetch_all(&mut *snapshot).await?,
                },
                left_out: sqlx::query_as::<_, LeftOutCase>(LEFT_OUT)
                    .bind(known_at)
                    .fetch_all(&mut *snapshot)
                    .await?,
            };
            snapshot.commit().await?;
            Ok(evidence)
        })
        .await
    }

    pub async fn newest_lesson_receipt_at(self) -> Result<Option<DateTime<Utc>>, PersistError> {
        Ok(sqlx::query_scalar(NEWEST_RECEIPT)
            .fetch_one(self.pool())
            .await?)
    }

    pub async fn selection_evidence_mark(self) -> Result<String, PersistError> {
        crate::metrics::time_db("selection_evidence_mark", async move {
            Ok(sqlx::query_scalar(EVIDENCE_MARK)
                .fetch_one(self.pool())
                .await?)
        })
        .await
    }
}
