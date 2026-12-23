use std::sync::Mutex;

use chrono::{Duration, Utc};

use super::{JudgeError, Judgment, Purpose, SupplyJudge, judge_batch};
use crate::store::persistence::supplied_items::PendingVerdict;
use crate::store::persistence::supplied_items::tests::Fixture;

#[derive(Default)]
struct SaysNotApplicable {
    asked: Mutex<Vec<i64>>,
}

impl SupplyJudge for SaysNotApplicable {
    fn model(&self) -> &str {
        "asked-model"
    }

    fn decides_without_model(&self) -> bool {
        true
    }

    async fn judge(
        &self,
        item: &PendingVerdict,
        _user: &str,
        _purpose: Purpose,
    ) -> Result<Judgment, JudgeError> {
        self.asked
            .lock()
            .map_err(|_| JudgeError::Failed("poisoned".to_owned()))?
            .push(item.item_id);
        Ok(Judgment::Label(super::prompt::Answer {
            verdict: "not_applicable".to_owned(),
            rationale: "asked".to_owned(),
            evidence: String::new(),
        }))
    }
}

async fn card(f: &Fixture, request: i64, slug: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "WITH thread AS (
             INSERT INTO work.threads (project_id, slug, title, status)
             SELECT s.project_id, $2, $2, 'active'
               FROM requests.requests r JOIN sessions.sessions s ON s.id = r.session_id
              WHERE r.id = $1
             RETURNING id)
         INSERT INTO memory.supplied_items
                (session_id, request_id, item_kind, thread_id, card_hash, route, item_text)
         SELECT r.session_id, r.id, 'card', thread.id, left(md5($2), 12), 'proxy',
                'Work thread `' || $2 || '`'
           FROM requests.requests r CROSS JOIN thread WHERE r.id = $1
         RETURNING id",
    )
    .bind(request)
    .bind(slug)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn call(
    f: &Fixture,
    request: i64,
    tool: &str,
    slug: &str,
    minutes: i32,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO tools.uses
             (wire_tool_use_id, request_id, ord, tool_name, input, session_id, created_at)
         SELECT 'toolu_' || gen_random_uuid(), r.id,
                (SELECT count(*) FROM tools.uses u WHERE u.request_id = r.id), $2,
                jsonb_build_object('slug', $3::text), r.session_id,
                now() + make_interval(mins => $4)
           FROM requests.requests r WHERE r.id = $1",
    )
    .bind(request)
    .bind(tool)
    .bind(slug)
    .bind(minutes)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn followed_by_machine_turn(f: &Fixture, turn: i64, next: i64) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.turn_facts f
            SET reply_window_segment_ids = ARRAY[machine.operator_turn_id]
           FROM requests.requests supplied, requests.requests machine
          WHERE supplied.id = $1 AND machine.id = $2
            AND f.operator_turn_id = supplied.operator_turn_id",
    )
    .bind(turn)
    .bind(next)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

type Stored = (String, String, String, Option<String>);

async fn verdict(f: &Fixture, item: i64) -> anyhow::Result<Stored> {
    Ok(sqlx::query_as(
        "SELECT verdict, evidence, model, question_set FROM memory.supplied_item_verdicts
          WHERE supplied_item_id = $1",
    )
    .bind(item)
    .fetch_one(f.handle.pool())
    .await?)
}

fn used(evidence: &str) -> Stored {
    (
        "used".to_owned(),
        evidence.to_owned(),
        "card_thread_call".to_owned(),
        None,
    )
}

const GET: &str = "mcp__tether__work_thread_get";
const CHECKPOINT: &str = "mcp__mike__work_thread_checkpoint";
const ADD_ENTRY: &str = "mcp__mike__work_thread_add_entry";

#[tokio::test]
async fn card_with_call_on_its_own_thread_is_used_and_only_the_others_are_asked()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let [supplied, machine, later] = [f.requests[0], f.requests[1], f.requests[2]];
    followed_by_machine_turn(&f, supplied, machine).await?;

    let read = card(&f, supplied, "read-at-once").await?;
    call(&f, supplied, ADD_ENTRY, "read-at-once", 0).await?;
    call(&f, supplied, GET, "read-at-once", 1).await?;
    let written = card(&f, supplied, "written-by-machine-turn").await?;
    call(&f, machine, CHECKPOINT, "written-by-machine-turn", 90).await?;
    let soon = card(&f, supplied, "written-in-13-minutes").await?;
    call(&f, later, ADD_ENTRY, " written-in-13-minutes ", 13).await?;

    let too_late = card(&f, supplied, "read-in-45-minutes").await?;
    call(&f, later, GET, "read-in-45-minutes", 45).await?;
    let before = card(&f, machine, "read-before-the-card").await?;
    call(&f, supplied, GET, "read-before-the-card", 0).await?;
    let other = card(&f, supplied, "never-opened").await?;
    call(&f, supplied, GET, "another-thread", 0).await?;
    call(
        &f,
        supplied,
        "mcp__mike__work_thread_list",
        "never-opened",
        0,
    )
    .await?;

    let judge = SaysNotApplicable::default();
    let pass = judge_batch(&f.handle, &judge, Utc::now() + Duration::hours(1)).await;

    assert_eq!((pass.judged, pass.failed), (6, 0));
    let mut asked = judge
        .asked
        .into_inner()
        .map_err(|_| anyhow::anyhow!("poisoned"))?;
    asked.sort_unstable();
    assert_eq!(asked, [too_late, before, other]);
    assert_eq!(
        verdict(&f, read).await?,
        used("mcp__tether__work_thread_get read-at-once")
    );
    assert_eq!(
        verdict(&f, written).await?,
        used("mcp__mike__work_thread_checkpoint written-by-machine-turn")
    );
    assert_eq!(
        verdict(&f, soon).await?,
        used("mcp__mike__work_thread_add_entry written-in-13-minutes")
    );
    assert_eq!(verdict(&f, other).await?.0, "not_applicable");
    f._db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn card_judged_not_applicable_under_an_old_question_set_becomes_used_when_its_thread_was_read()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let item = card(&f, f.requests[0], "read-at-once").await?;
    call(&f, f.requests[0], GET, "read-at-once", 0).await?;
    sqlx::query(
        "INSERT INTO memory.supplied_item_verdicts
             (supplied_item_id, verdict, rationale, evidence, model, input_text, question_set)
         VALUES ($1, 'not_applicable', '', '', 'typesafe/jev-1.14', '', 'supply_verdict_v4')",
    )
    .bind(item)
    .execute(f.handle.pool())
    .await?;

    let judge = SaysNotApplicable::default();
    let pass = judge_batch(&f.handle, &judge, Utc::now() + Duration::hours(1)).await;

    assert_eq!((pass.judged, pass.rejudged), (0, 1));
    assert_eq!(
        verdict(&f, item).await?,
        used("mcp__tether__work_thread_get read-at-once")
    );
    f._db.cleanup().await?;
    Ok(())
}
