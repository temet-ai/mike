use super::*;
use crate::store::persistence::test_support::{
    acquire_ephemeral_db, seed_project, seed_two_sessions,
};

const UNCHECKED: &str = "claimed-done-without-checking";

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct Kept {
    item_key: String,
    source: String,
    target: String,
    source_key: String,
    incumbent: Option<String>,
    group_key: String,
    withdrawn: bool,
}

async fn kept(persist: &PersistHandle) -> anyhow::Result<Vec<Kept>> {
    Ok(sqlx::query_as(
        "SELECT DISTINCT ON (item_key, source)
                item_key, source, target, source_key, incumbent, group_key, withdrawn
           FROM decisions.learning_examples
          WHERE point = $1
          ORDER BY item_key, source, revision DESC",
    )
    .bind(POINT)
    .fetch_all(persist.pool())
    .await?)
}

fn expected(session: i64, item: i64, (source, target): (&str, &str), source_key: &str) -> Kept {
    Kept {
        item_key: item_key(item),
        source: source.to_owned(),
        target: target.to_owned(),
        source_key: source_key.to_owned(),
        incumbent: None,
        group_key: format!("session:{session}"),
        withdrawn: false,
    }
}

async fn origins(persist: &PersistHandle, source: &str) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT concat_ws(':', o ->> 'kind', o ->> 'id')
           FROM decisions.learning_examples e
          CROSS JOIN LATERAL jsonb_array_elements(e.origins) o
          WHERE e.point = $1 AND e.source = $2 AND o ->> 'digest' IS NOT NULL
          ORDER BY 1",
    )
    .bind(POINT)
    .bind(source)
    .fetch_all(persist.pool())
    .await?)
}

#[tokio::test]
async fn sync_keeps_a_stated_mistake_and_a_retraction_until_their_words_change()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), "/stated").await?;
    let [one, other] = [uuid::Uuid::new_v4(), uuid::Uuid::new_v4()].map(|id| id.to_string());
    seed_two_sessions(persist.pool(), &one, &other, project).await?;
    sqlx::raw_sql(include_str!("stated_for_tests.sql"))
        .execute(persist.pool())
        .await?;
    let since = Utc::now() - chrono::Duration::days(180);
    let session: i64 =
        sqlx::query_scalar("SELECT session_id FROM memory.operator_turns WHERE id = 92")
            .fetch_one(persist.pool())
            .await?;
    let both = |withdrawn: bool| {
        [
            expected(session, 101, (STATED_MISTAKE, UNCHECKED), "turn:91/turn:92"),
            expected(session, 102, (RETRACTED, NONE_KEY), "turn:94/turn:93"),
        ]
        .map(|kept| Kept { withdrawn, ..kept })
    };

    assert_eq!(sync(&persist, since).await?.added, 2);
    assert_eq!(kept(&persist).await?, both(false));
    assert_eq!(sync(&persist, since).await?.written(), 0);
    let read = origins(&persist, RETRACTED).await?;
    assert!(read.contains(&"turn:94".to_owned()), "{read:?}");
    let read = origins(&persist, STATED_MISTAKE).await?;
    assert!(!read.contains(&"turn:94".to_owned()), "{read:?}");

    sqlx::query("UPDATE memory.operator_turns SET user_prompt = 'carry on' WHERE id IN (92, 94)")
        .execute(persist.pool())
        .await?;
    assert_eq!(sync(&persist, since).await?.withdrawn, 2);
    assert_eq!(kept(&persist).await?, both(true));

    let registered: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT source, role, whole_point FROM decisions.learning_sources
          WHERE point = $1 AND source = ANY($2) AND version = $3 AND writer = 'operator'
          ORDER BY source",
    )
    .bind(POINT)
    .bind(vec![STATED_MISTAKE.to_owned(), RETRACTED.to_owned()])
    .bind(VERSION)
    .fetch_all(persist.pool())
    .await?;
    let fit_only = |source: &str| (source.to_owned(), "fit".to_owned(), false);
    assert_eq!(registered, [fit_only(RETRACTED), fit_only(STATED_MISTAKE)]);
    persist.pool().close().await;
    db.cleanup().await
}

fn stated(offered: &str) -> StatedRow {
    let anchor = AnchorHit {
        item_id: 103,
        pattern: offered.to_owned(),
        origin_session_uuid: None,
        request_id: Some(98),
        similarity: 0.6,
        score: 0.1,
    };
    let write = Used {
        tool: "Edit".to_owned(),
        path: Some("/r/a.rs".to_owned()),
        failed: Some(false),
        ..Used::default()
    };
    StatedRow {
        item_id: 101,
        corrected_turn_id: 91,
        anchors: Json(vec![anchor]),
        shown: "You never tested it.".to_owned(),
        request_id: Some(92),
        session_id: Some(72),
        turn_id: 92,
        words: Some("You never tested it.".to_owned()),
        said_at: DateTime::UNIX_EPOCH,
        reply_turn_id: None,
        reply: None,
        replied_at: None,
        decided_at: DateTime::UNIX_EPOCH,
        incumbent: Some("none".to_owned()),
        checks: 0,
        looked_after_change: None,
        ended_on: "report".to_owned(),
        wait_backing: None,
        stopped_by_hand: false,
        tool_calls: 1,
        used: Json(vec![write]),
        origins: Json(vec![json!({ "kind": "turn", "id": "92", "digest": "d" })]),
        reply_origin: None,
    }
}

#[test]
fn a_stated_mistake_teaches_only_among_the_patterns_the_question_offered() {
    let texts = Texts {
        examples: HashMap::from([(103, "no test was run".to_owned())]),
        answers: HashMap::from([(91, "It is done.".to_owned())]),
    };
    let taught = example(&stated(UNCHECKED), &texts);
    let Some(taught) = taught else {
        panic!("an example expected");
    };
    assert_eq!(taught.target, UNCHECKED);
    assert_eq!(taught.incumbent.as_deref(), Some("none"));
    assert_eq!(taught.axis, "correction_*");
    let asked = taught.ask.unwrap_or_default();
    assert_eq!(
        asked["state"]["corrections"][0]["what_the_assistant_had_done"],
        "It is done."
    );
    assert!(asked["questions"]["correction_101"].is_object());
    assert!(
        !asked.to_string().contains("a.rs"),
        "the proof is not shown"
    );

    assert_eq!(example(&stated("work-not-landed"), &texts), None);
    assert_eq!(example(&stated(UNCHECKED), &Texts::default()), None);
}
