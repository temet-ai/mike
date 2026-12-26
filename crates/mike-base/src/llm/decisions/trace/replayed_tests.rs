use anyhow::Context as _;
use serde_json::json;
use uuid::Uuid;

use super::fixtures::{Stage, asks, stage_of_its_own, yes};
use super::withdrawn_tests::{leave_out, lesson_of, turns};
use super::{ItemTrace, SourceRef, Trace, settled};
use crate::llm::decisions::record::DecisionSubject;

const LISTS_ITS_SOURCES: &str = "replayed";
const NAMES_ITS_LESSONS: &str = "lesson_supply";
const READS_ITS_OWN_SESSION: &str = "directive";
const NO_SUCH_LESSON: i64 = 999_999_999;

fn read_from(kind: &'static str, id: impl ToString) -> Trace {
    Trace {
        sources: vec![SourceRef {
            kind,
            id: id.to_string(),
            revision: None,
            happened_at: None,
            available_at: None,
        }],
        ..Trace::default()
    }
}

fn about(item_key: String) -> Trace {
    Trace {
        items: [("q".to_owned(), ItemTrace::of(item_key))].into(),
        ..Trace::default()
    }
}

async fn recorded(
    stage: &Stage,
    point: &'static str,
    session: i64,
    trace: Trace,
) -> anyhow::Result<i64> {
    let state = json!({ "read": format!("{:?}{:?}", trace.sources, trace.items) });
    let subject = DecisionSubject {
        session_id: Some(session),
        trace,
        ..DecisionSubject::default()
    };
    let asked = stage
        .decider(point)
        .ask("replayed_v1", state, asks(&["q"]), subject, json!({}))
        .await;
    settled(&stage.persist).await;
    asked.record_id.context("a record")
}

async fn mail_from(stage: &Stage, session: i64) -> anyhow::Result<Uuid> {
    let message = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mailbox.messages (message_uuid, body, from_session_id) VALUES ($1, 'm', $2)",
    )
    .bind(message)
    .bind(session)
    .execute(stage.persist.pool())
    .await?;
    Ok(message)
}

async fn may_be_replayed(stage: &Stage, records: &[i64]) -> anyhow::Result<Vec<bool>> {
    let one_by_one: Vec<bool> = sqlx::query_scalar(
        "SELECT decisions.replay_may_read_record(x.id)
           FROM unnest($1::bigint[]) WITH ORDINALITY AS x (id, at) ORDER BY x.at",
    )
    .bind(records)
    .fetch_all(stage.persist.pool())
    .await?;
    let together: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM decisions.replay_may_read_records($1) AS may (id)")
            .bind(records)
            .fetch_all(stage.persist.pool())
            .await?;
    let on_a_page: Vec<bool> = records.iter().map(|id| together.contains(id)).collect();
    assert_eq!(one_by_one, on_a_page, "a page and a single question agree");
    Ok(one_by_one)
}

#[tokio::test]
async fn text_taken_from_a_session_left_out_is_not_replayed_before_the_hourly_pass_empties_it()
-> anyhow::Result<()> {
    let Some(stage) = stage_of_its_own().await? else {
        return Ok(());
    };
    stage.answers(200, json!({ "q": yes(0.8) })).await;
    let gone = turns(&stage).await?;
    let stays = turns(&stage).await?.session;
    let (theirs, own) = (
        lesson_of(&stage, gone.session).await?,
        lesson_of(&stage, stays).await?,
    );
    let mail = mail_from(&stage, gone.session).await?;
    let mut records = Vec::new();
    for (point, trace) in [
        (LISTS_ITS_SOURCES, read_from("lesson", own)),
        (NAMES_ITS_LESSONS, about(format!("prompt:5/lesson:{own}"))),
        (LISTS_ITS_SOURCES, read_from("lesson", theirs)),
        (
            NAMES_ITS_LESSONS,
            about(format!("prompt:5/lesson:{theirs}")),
        ),
        (LISTS_ITS_SOURCES, read_from("message", mail)),
        (LISTS_ITS_SOURCES, read_from("turn", gone.ids[0])),
    ] {
        records.push(recorded(&stage, point, stays, trace).await?);
    }
    assert_eq!(may_be_replayed(&stage, &records).await?, [true; 6]);

    leave_out(&stage, gone.session, None).await?;
    let emptied: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM decisions.records WHERE text_withdrawn_at IS NOT NULL",
    )
    .fetch_one(stage.persist.pool())
    .await?;
    assert_eq!(emptied, 0, "the hourly pass has not run");
    let only_its_own = [true, true, false, false, false, false];
    assert_eq!(may_be_replayed(&stage, &records).await?, only_its_own);

    sqlx::query("UPDATE eval.population_exclusions SET withdrawn_at = now()")
        .execute(stage.persist.pool())
        .await?;
    assert_eq!(may_be_replayed(&stage, &records).await?, [true; 6]);
    Ok(())
}

async fn as_if_from_before(stage: &Stage, records: &[i64]) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE decisions.opportunities o SET origin = 'backfill'
           FROM decisions.attempts a
          WHERE a.opportunity_id = o.id AND a.record_id = ANY($1)",
    )
    .bind(records)
    .execute(stage.persist.pool())
    .await?;
    sqlx::query(
        "UPDATE decisions.snapshots n SET sources = '[]'
           FROM decisions.attempts a
          WHERE a.opportunity_id = n.opportunity_id AND a.record_id = ANY($1)",
    )
    .bind(records)
    .execute(stage.persist.pool())
    .await?;
    Ok(())
}

async fn held_on_the_page(stage: &Stage, records: &[i64]) -> anyhow::Result<Vec<Option<String>>> {
    Ok(sqlx::query_scalar(
        "SELECT decisions.why_text_is_held(x.id)
           FROM unnest($1::bigint[]) WITH ORDINALITY AS x (id, at) ORDER BY x.at",
    )
    .bind(records)
    .fetch_all(stage.persist.pool())
    .await?)
}

#[tokio::test]
async fn an_older_decision_gives_its_text_only_when_it_says_whose_it_is() -> anyhow::Result<()> {
    let Some(stage) = stage_of_its_own().await? else {
        return Ok(());
    };
    stage.answers(200, json!({ "q": yes(0.8) })).await;
    let session = turns(&stage).await?.session;
    let lesson = lesson_of(&stage, session).await?;
    let mut records = Vec::new();
    for (point, trace) in [
        (READS_ITS_OWN_SESSION, Trace::default()),
        (
            NAMES_ITS_LESSONS,
            about(format!("prompt:5/lesson:{lesson}")),
        ),
        (
            NAMES_ITS_LESSONS,
            about(format!("prompt:5/lesson:{NO_SUCH_LESSON}")),
        ),
        (LISTS_ITS_SOURCES, read_from("lesson", lesson)),
        (LISTS_ITS_SOURCES, Trace::default()),
    ] {
        records.push(recorded(&stage, point, session, trace).await?);
    }
    assert_eq!(
        may_be_replayed(&stage, &records).await?,
        [true, true, false, true, false]
    );
    assert_eq!(held_on_the_page(&stage, &records).await?, vec![None; 5]);

    as_if_from_before(&stage, &records).await?;
    assert_eq!(
        may_be_replayed(&stage, &records).await?,
        [true, true, false, false, false]
    );
    let unknown = || Some("sources_not_known".to_owned());
    assert_eq!(
        held_on_the_page(&stage, &records).await?,
        [None, None, unknown(), unknown(), unknown()]
    );
    let counted: i64 =
        sqlx::query_scalar("SELECT count(*) FROM decisions.replay_may_count_records($1)")
            .bind(&records)
            .fetch_one(stage.persist.pool())
            .await?;
    assert_eq!(counted, 5, "their answers still count");

    leave_out(&stage, session, None).await?;
    let left_out = vec![Some("left_out".to_owned()); 5];
    assert_eq!(held_on_the_page(&stage, &records).await?, left_out);
    Ok(())
}
