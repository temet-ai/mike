use crate::store::persistence::lessons_repo::LessonsPersist as _;

use chrono::{Duration, Utc};

use super::prompt::Answer;
use super::{JudgeError, SupplyJudge, jev, judge_batch};
use crate::store::persistence::supplied_items::tests::Fixture;
use crate::store::persistence::supplied_items::{NewVerdict, PendingVerdict, SuppliedLesson};

struct JevLike {
    verdict: &'static str,
    decides: bool,
}

impl SupplyJudge for JevLike {
    fn model(&self) -> &str {
        "jev-test"
    }

    fn question_set(&self) -> Option<&str> {
        Some(jev::QUESTION_SET)
    }

    fn decides_without_model(&self) -> bool {
        self.decides
    }

    async fn judge(
        &self,
        _item: &PendingVerdict,
        _user: &str,
        _purpose: super::Purpose,
    ) -> Result<super::Judgment, JudgeError> {
        Ok(super::Judgment::Label(Answer {
            verdict: self.verdict.to_owned(),
            rationale: "Jev: judged again".to_owned(),
            evidence: String::new(),
        }))
    }
}

type Row = (String, Option<String>, String, Option<String>);

async fn row(f: &Fixture, item: i64) -> anyhow::Result<Row> {
    Ok(sqlx::query_as(
        "SELECT verdict, question_set, model, hand_verdict
           FROM memory.supplied_item_verdicts WHERE supplied_item_id = $1",
    )
    .bind(item)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn three_judged_items(f: &Fixture) -> anyhow::Result<[i64; 3]> {
    let lessons: Vec<SuppliedLesson> = f
        .lessons
        .iter()
        .map(|&lesson_id| SuppliedLesson {
            lesson_id,
            route: "proxy",
            score: None,
        })
        .collect();
    for request in [f.requests[0], f.requests[1]] {
        f.handle
            .lessons()
            .record_supplied_lessons(request, f.session, &lessons, Default::default())
            .await?;
    }
    let mut ids: Vec<i64> = sqlx::query_scalar(
        "SELECT i.id FROM memory.supplied_items i
           JOIN sessions.sessions s ON s.id = i.session_id
          WHERE s.session_uuid = $1 ORDER BY i.id",
    )
    .bind(f.session)
    .fetch_all(f.handle.pool())
    .await?;
    ids.truncate(3);
    let [old, hand, model] = <[i64; 3]>::try_from(ids)
        .map_err(|ids| anyhow::anyhow!("expected three items, got {ids:?}"))?;
    for (item, question_set) in [
        (old, Some("supply_verdict_v4")),
        (hand, Some("supply_verdict_v3")),
        (model, None),
    ] {
        f.handle
            .lessons()
            .insert_supply_verdict(&NewVerdict {
                item_id: item,
                verdict: "used",
                rationale: "Jev: acted on memory 0.85, subject matches 0.12",
                evidence: "",
                model: "old",
                input_text: "input",
                question_set,
            })
            .await?;
    }
    f.handle
        .lessons()
        .set_supply_hand_verdict(hand, "not_applicable", "operator")
        .await?;
    Ok([old, hand, model])
}

#[tokio::test]
async fn supply_verdict_rejudge_replaces_old_question_set_jev_verdicts_only() -> anyhow::Result<()>
{
    let f = Fixture::boot().await?;
    let [old, hand, model] = three_judged_items(&f).await?;
    let judge = JevLike {
        verdict: "not_applicable",
        decides: true,
    };
    let now = Utc::now() + Duration::hours(1);

    let before = f.handle.lessons().supply_history_progress().await?;
    assert_eq!(before.pending, 1);
    let pass = judge_batch(&f.handle, &judge, now).await;
    let after = f.handle.lessons().supply_history_progress().await?;
    assert_eq!((after.pending, after.settled), (0, 1));

    assert_eq!(
        (pass.rejudged, pass.failed, pass.database_failed),
        (1, 0, false)
    );
    assert_eq!(
        row(&f, old).await?,
        (
            "not_applicable".to_owned(),
            Some(jev::QUESTION_SET.to_owned()),
            "jev-test".to_owned(),
            None
        )
    );
    assert_eq!(
        row(&f, hand).await?,
        (
            "used".to_owned(),
            Some("supply_verdict_v3".to_owned()),
            "old".to_owned(),
            Some("not_applicable".to_owned())
        ),
        "a hand-checked verdict is left alone"
    );
    assert_eq!(
        row(&f, model).await?,
        ("used".to_owned(), None, "old".to_owned(), None),
        "a model-written verdict is left alone"
    );
    let again = judge_batch(&f.handle, &judge, now).await;
    assert_eq!(
        again.rejudged, 0,
        "a verdict under the current set is not judged again"
    );
    Ok(())
}

#[tokio::test]
async fn supply_verdict_rejudge_waits_while_jev_is_not_deciding() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let [old, _, _] = three_judged_items(&f).await?;
    let judge = JevLike {
        verdict: "not_applicable",
        decides: false,
    };

    let pass = judge_batch(&f.handle, &judge, Utc::now() + Duration::hours(1)).await;

    assert_eq!(pass.rejudged, 0);
    assert_eq!(row(&f, old).await?.0, "used");
    Ok(())
}
