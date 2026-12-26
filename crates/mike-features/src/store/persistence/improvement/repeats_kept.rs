use std::time::Duration;

use serde_json::Value;

use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq)]
pub struct PairAnswer {
    pub text_a: String,
    pub text_b: String,
    pub same: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AskedQuestion {
    pub set: &'static str,
    pub wording: Value,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NewPairAnswer<'a> {
    pub a: (i64, &'a str),
    pub b: (i64, &'a str),
    pub same: Option<f64>,
}

impl NewPairAnswer<'_> {
    fn by_turn(self) -> Self {
        if self.a.0 <= self.b.0 {
            return self;
        }
        Self {
            a: self.b,
            b: self.a,
            ..self
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeptResult {
    pub result: Value,
    pub age: Duration,
}

impl crate::store::persistence::eval_repo::EvalDb<'_> {
    pub async fn repeat_pair_answers(
        self,
        question: &AskedQuestion,
        texts: &[String],
    ) -> Result<Vec<PairAnswer>, PersistError> {
        crate::metrics::time_db("repeat_pair_answers", async move {
            Ok(sqlx::query_as!(
                PairAnswer,
                r#"WITH said AS MATERIALIZED (
                       SELECT DISTINCT t.words, decisions.learning_text_digest(t.words) AS digest
                         FROM unnest($3::text[]) AS t (words)
                   )
                   SELECT a.words AS "text_a!", b.words AS "text_b!", p.same
                     FROM eval.repeat_pair_answers p
                     JOIN said a
                       ON a.digest = coalesce(p.digest_a, decisions.learning_text_digest(p.text_a))
                     JOIN said b
                       ON b.digest = coalesce(p.digest_b, decisions.learning_text_digest(p.text_b))
                    WHERE p.question_set = $1 AND p.question = $2
                    ORDER BY p.answered_at, p.turn_a_id, p.turn_b_id"#,
                question.set,
                question.wording,
                texts,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn keep_repeat_pair_answers(
        self,
        question: &AskedQuestion,
        record_id: Option<i64>,
        answers: &[NewPairAnswer<'_>],
    ) -> Result<(), PersistError> {
        let ordered: Vec<NewPairAnswer<'_>> = answers.iter().map(|a| a.by_turn()).collect();
        let turns_a: Vec<i64> = ordered.iter().map(|p| p.a.0).collect();
        let turns_b: Vec<i64> = ordered.iter().map(|p| p.b.0).collect();
        let texts_a: Vec<String> = ordered.iter().map(|p| p.a.1.to_owned()).collect();
        let texts_b: Vec<String> = ordered.iter().map(|p| p.b.1.to_owned()).collect();
        let same: Vec<Option<f64>> = ordered.iter().map(|p| p.same).collect();
        crate::metrics::time_db("keep_repeat_pair_answers", async move {
            sqlx::query!(
                "INSERT INTO eval.repeat_pair_answers
                     (turn_a_id, turn_b_id, question_set, question, digest_a, digest_b, same, record_id)
                 SELECT a.id, b.id, $7, $5, decisions.learning_text_digest(new.text_a),
                        decisions.learning_text_digest(new.text_b), new.same, $8
                   FROM unnest($1::bigint[], $2::bigint[], $3::text[], $4::text[], $6::float8[])
                        AS new(turn_a, turn_b, text_a, text_b, same)
                   JOIN memory.operator_turns a ON a.id = new.turn_a
                   JOIN memory.operator_turns b ON b.id = new.turn_b
                 ON CONFLICT (turn_a_id, turn_b_id, question_set) DO UPDATE
                    SET digest_a = EXCLUDED.digest_a, digest_b = EXCLUDED.digest_b,
                        text_a = NULL, text_b = NULL,
                        question = EXCLUDED.question, same = EXCLUDED.same,
                        record_id = EXCLUDED.record_id, answered_at = now()",
                &turns_a,
                &turns_b,
                &texts_a,
                &texts_b,
                question.wording,
                &same as &[Option<f64>],
                question.set,
                record_id,
            )
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }

    pub async fn repeat_result(self, weeks: i64) -> Result<Option<KeptResult>, PersistError> {
        crate::metrics::time_db("repeat_result", async move {
            let row = sqlx::query!(
                r#"SELECT kept.result AS "result!",
                          GREATEST(EXTRACT(EPOCH FROM now() - kept.computed_at), 0)::float8 AS "age_secs!"
                     FROM eval.repeat_results kept
                    WHERE kept.weeks = $1 AND kept.result IS NOT NULL
                      AND NOT EXISTS (
                          SELECT 1 FROM eval.population_exclusions x
                           WHERE x.withdrawn_at IS NULL
                             AND x.created_at >= coalesce(kept.read_at, '-infinity'))"#,
                weeks,
            )
            .fetch_optional(&self.pool)
            .await?;
            Ok(row.map(|row| KeptResult {
                result: row.result,
                age: Duration::try_from_secs_f64(row.age_secs).unwrap_or(Duration::MAX),
            }))
        })
        .await
    }

    pub async fn claim_repeat_renewal(
        self,
        weeks: i64,
        due_after: Duration,
        hold: Duration,
    ) -> Result<Option<i64>, PersistError> {
        let machine = self.host_machine();
        crate::metrics::time_db("claim_repeat_renewal", async move {
            Ok(sqlx::query_scalar!(
                "INSERT INTO eval.repeat_results AS kept (weeks, claim, claimed_at, claimed_until, machine_uuid)
                 VALUES ($1, 1, now(), now() + make_interval(secs => $3::float8), $4)
                 ON CONFLICT (weeks) DO UPDATE
                    SET claim = kept.claim + 1, claimed_at = EXCLUDED.claimed_at,
                        claimed_until = EXCLUDED.claimed_until,
                        machine_uuid = EXCLUDED.machine_uuid
                  WHERE (kept.claimed_until IS NULL OR kept.claimed_until <= now())
                    AND (kept.computed_at IS NULL
                         OR kept.computed_at <= now() - make_interval(secs => $2::float8)
                         OR EXISTS (SELECT 1 FROM eval.population_exclusions x
                                     WHERE x.withdrawn_at IS NULL
                                       AND x.created_at >= coalesce(kept.read_at, '-infinity')))
                 RETURNING claim",
                weeks,
                due_after.as_secs_f64(),
                hold.as_secs_f64(),
                machine,
            )
            .fetch_optional(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn store_repeat_result(
        self,
        weeks: i64,
        claim: i64,
        result: &Value,
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("store_repeat_result", async move {
            let stored = sqlx::query!(
                "UPDATE eval.repeat_results
                    SET result = $3, computed_at = now(), read_at = claimed_at, claimed_until = NULL
                  WHERE weeks = $1 AND claim = $2",
                weeks,
                claim,
                result,
            )
            .execute(&self.pool)
            .await?;
            Ok(stored.rows_affected() > 0)
        })
        .await
    }
}

#[cfg(test)]
#[path = "repeats_kept_db_tests.rs"]
mod db_tests;
