use serde_json::Value;
use sqlx::{Postgres, Transaction};

use super::{NewFinding, NewFollowup, followups};
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistError;

const INSERT_FINDING: &str = include_str!("sql/engineer/insert_finding.sql");
const ASK: &str = include_str!("sql/engineer/ask_questions.sql");
const ANSWER: &str = include_str!("sql/engineer/answer_questions.sql");
const REFUSE: &str = include_str!("sql/engineer/refuse_run.sql");
const COST: &str = include_str!("sql/engineer/record_cost.sql");

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QuestionAnswer {
    pub(crate) id: i64,
    pub(crate) answer: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FollowupDraft {
    pub(crate) kind: String,
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) owning_part: Option<String>,
    pub(crate) same_as: Option<i64>,
}

#[derive(Debug, Clone)]
pub(crate) struct AcceptedRun<'a> {
    pub(crate) run_id: i64,
    pub(crate) exit_code: Option<i32>,
    pub(crate) finding: &'a NewFinding,
    pub(crate) ruled_out: &'a Value,
    pub(crate) questions: &'a [String],
    pub(crate) answers: &'a [QuestionAnswer],
    pub(crate) followups: &'a [FollowupDraft],
    pub(crate) root_cause: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Accepted {
    pub(crate) finding_id: i64,
    pub(crate) ignored_answers: Vec<i64>,
}

async fn insert_finding(
    tx: &mut Transaction<'_, Postgres>,
    run: &AcceptedRun<'_>,
) -> Result<Option<(i64, Option<i64>)>, sqlx::Error> {
    let finding = run.finding;
    sqlx::query_as(INSERT_FINDING) // grader-allow: runtime include_str! query, as the Wright persistence is written
        .bind(run.run_id)
        .bind(&finding.symptom)
        .bind(&finding.suspected_cause)
        .bind(finding.confirmed_cause.as_deref())
        .bind(finding.cause_established)
        .bind(finding.owning_part.as_deref())
        .bind(&finding.kind)
        .bind(&finding.remedy)
        .bind(&finding.evidence)
        .bind(run.exit_code)
        .bind(run.ruled_out)
        .fetch_optional(&mut **tx)
        .await
}

async fn settle_questions(
    tx: &mut Transaction<'_, Postgres>,
    run: &AcceptedRun<'_>,
    finding_id: i64,
    problem_id: i64,
) -> Result<Vec<i64>, sqlx::Error> {
    let ids: Vec<i64> = run.answers.iter().map(|answer| answer.id).collect();
    let answers: Vec<&str> = run.answers.iter().map(|a| a.answer.as_str()).collect();
    let answered: Vec<i64> = sqlx::query_scalar(ANSWER)
        .bind(problem_id)
        .bind(finding_id)
        .bind(&ids)
        .bind(&answers)
        .fetch_all(&mut **tx)
        .await?;
    sqlx::query(ASK) // grader-allow: runtime include_str! query, as the Wright persistence is written
        .bind(problem_id)
        .bind(finding_id)
        .bind(run.questions)
        .execute(&mut **tx)
        .await?;
    Ok(ids
        .into_iter()
        .filter(|id| !answered.contains(id))
        .collect())
}

async fn link_followups(
    tx: &mut Transaction<'_, Postgres>,
    run: &AcceptedRun<'_>,
    finding_id: i64,
    check: Option<&str>,
) -> Result<(), sqlx::Error> {
    for draft in run.followups {
        let new = NewFollowup {
            kind: &draft.kind,
            check_name: check,
            owning_part: draft.owning_part.as_deref(),
            title: &draft.title,
            body: &draft.body,
            finding_id,
            same_as: draft.same_as,
        };
        followups::record(tx, &new).await?;
    }
    let Some(followup_id) = run.root_cause else {
        return Ok(());
    };
    let title: Option<String> =
        sqlx::query_scalar("SELECT title FROM wright.followups WHERE id = $1")
            .bind(followup_id)
            .fetch_optional(&mut **tx)
            .await?;
    let title = title
        .unwrap_or_else(|| format!("Find why the check keeps failing (follow-up {followup_id})"));
    let finding = run.finding;
    let new = NewFollowup {
        kind: "root_cause",
        check_name: check,
        owning_part: finding.owning_part.as_deref(),
        title: &title,
        body: finding
            .confirmed_cause
            .as_deref()
            .unwrap_or(&finding.suspected_cause),
        finding_id,
        same_as: Some(followup_id),
    };
    followups::record(tx, &new).await.map(drop)
}

impl crate::store::persistence::wright_repo::WrightDb<'_> {
    pub(crate) async fn accept_wright_finding(
        self,
        run: &AcceptedRun<'_>,
    ) -> Result<Option<Accepted>, PersistError> {
        let mut tx = self.pool().begin().await?;
        let Some((finding_id, problem_id)) = insert_finding(&mut tx, run).await? else {
            return Ok(None);
        };
        let mut check: Option<String> = None;
        let mut ignored_answers = Vec::new();
        if let Some(problem_id) = problem_id {
            check = sqlx::query_scalar("SELECT check_name FROM wright.problems WHERE id = $1")
                .bind(problem_id)
                .fetch_optional(&mut *tx)
                .await?;
            ignored_answers = settle_questions(&mut tx, run, finding_id, problem_id).await?;
        }
        link_followups(&mut tx, run, finding_id, check.as_deref()).await?;
        tx.commit().await?;
        self.feed_memos
            .record(RowChangedTable::WrightFollowups, None);
        Ok(Some(Accepted {
            finding_id,
            ignored_answers,
        }))
    }

    pub(crate) async fn refuse_wright_output(
        self,
        run_id: i64,
        exit_code: Option<i32>,
        reason: &str,
        output: &str,
    ) -> Result<bool, PersistError> {
        let ended: Option<i64> = sqlx::query_scalar(REFUSE)
            .bind(run_id)
            .bind(exit_code)
            .bind(reason)
            .bind(output)
            .fetch_optional(self.pool())
            .await?;
        Ok(ended.is_some())
    }

    pub(crate) async fn record_wright_cost(
        self,
        run_id: i64,
        cost_usd: f64,
    ) -> Result<(), PersistError> {
        sqlx::query(COST) // grader-allow: runtime include_str! query, as the Wright persistence is written
            .bind(run_id)
            .bind(cost_usd)
            .execute(self.pool())
            .await?;
        Ok(())
    }
}
