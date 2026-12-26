use crate::lesson_cache::assignment::SentBy;
use crate::llm::decisions::typed_stub;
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

    fn question_set(&self, item: &PendingVerdict) -> Option<&str> {
        Some(jev::question_set(item.asker))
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
            choice: None,
            supplies: None,
            sent_by: SentBy::NoDecision,
            as_sent: None,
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

pub(super) async fn admitted_while_claude_is_failing(f: &Fixture) -> anyhow::Result<()> {
    use crate::llm::link_state;
    use crate::machine_state::{Capability, CapabilityRow, join::join_as};
    use crate::state_store::LinkRow;

    let handle = &f.handle;
    join_as(
        handle,
        uuid::Uuid::new_v4(),
        "judge",
        &crate::worker_roles::names(),
    )
    .await?;
    handle
        .record_capabilities(&[
            CapabilityRow::new(Capability::OpenRouterKey, true, None),
            CapabilityRow::new(Capability::ClaudeCli, true, None),
        ])
        .await?;
    sqlx::query(
        "INSERT INTO config.settings(key, value) VALUES ('judge_lessons.model', to_jsonb('claude/sonnet'::text))
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value",
    ).execute(handle.pool()).await?;
    link_state::save(
        &link_state::provider_key("claude"),
        LinkRow {
            failing_since: Some(Utc::now() - Duration::minutes(11)),
            timeout_streak: 1,
            ..LinkRow::default()
        },
    );
    assert!(
        !handle
            .may_execute_worker(&crate::worker_roles::SUPPLY_VERDICT_MODEL)
            .await
    );
    assert!(
        handle
            .holds_worker_role(super::LEASE_ROLE, super::TICK_INTERVAL)
            .await
    );
    Ok(())
}

#[tokio::test]
async fn supply_verdict_rejudge_replaces_old_question_set_jev_verdicts_only() -> anyhow::Result<()>
{
    let f = Fixture::boot().await?;
    admitted_while_claude_is_failing(&f).await?;
    let [old, hand, model] = three_judged_items(&f).await?;
    let server = crate::reminders::supply_floor::rows_tests::stub(
        200,
        serde_json::json!({
            "model": "small-1",
            "answers": {
                "situation_met": {"type": "noul", "noul": 0.1},
                "next_message_corrects_memory": {"type": "noul", "noul": 0.1},
                "acted_on_memory": {"type": "noul", "noul": 0.9}
            },
            "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
        }),
    )
    .await;
    let decider = crate::llm::decisions::point::Decider::for_point(
        &f.handle,
        true,
        &typed_stub::overlay(&server.uri()),
        jev::POINT,
    )
    .ok_or_else(|| anyhow::anyhow!("no supply decider"))?;
    let model_name = decider.model().to_owned();
    let fallback = super::ModelJudge {
        llm: Err("Claude unavailable".to_owned()),
        model: "claude/sonnet".to_owned(),
        system: String::new(),
    };
    let judge = jev::JevJudge::new(&fallback, decider);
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
            model_name,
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

#[tokio::test]
async fn the_rubric_stays_the_one_stored_verdicts_were_judged_under() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let overlay = crate::settings::SettingsOverlay::default();
    let decider =
        crate::llm::decisions::point::Decider::for_point(&f.handle, true, &overlay, jev::POINT)
            .ok_or_else(|| anyhow::anyhow!("no supply decider"))?;
    let inner = JevLike {
        verdict: "used",
        decides: true,
    };
    assert_eq!(
        jev::JevJudge::new(&inner, decider).rubric(),
        "47d7c14f13de292c89eef7db74e4ef3c86d1a59c7e518306bd6abc0483c84f28"
    );
    Ok(())
}
