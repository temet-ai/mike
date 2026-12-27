use chrono::TimeZone as _;
use serde_json::json;

use super::*;
use crate::store::persistence::test_support::{
    acquire_ephemeral_db, seed_project, seed_two_sessions,
};

fn at(minute: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 27, 5, minute, 0)
        .single()
        .unwrap_or_default()
}

fn row(turn_id: i64, words: &str, accepted: bool) -> TypedRow {
    TypedRow {
        kind: "directive".to_owned(),
        id: 4,
        accepted,
        settled_at: at(30),
        turn_id,
        words: words.to_owned(),
        variant: "proposal_order_v1".to_owned(),
        axis: "directive_*".to_owned(),
        question_key: "directive_4".to_owned(),
        item_key: "review:directive:4".to_owned(),
        session_id: None,
        group_key: "session:7".to_owned(),
        decided_at: at(1),
        features: Some(json!({ "directive_4": { "evidence_count": 3.0 } })),
        incumbent: Some("accept".to_owned()),
        call: json!({
            "state": { "proposals": [{ "id": 4 }] },
            "questions": { "directive_4": {
                "type": "choice",
                "criteria": { "accept": "a", "reject": "r", "duplicate": "d" },
            } },
            "question_key": "directive_4",
        }),
        origins: Json(vec![json!({ "kind": "turn", "id": "1", "digest": "d" })]),
    }
}

#[test]
fn a_disposition_is_read_for_the_number_he_gives_it_to() {
    let said = "Go through the directive proposals: accept 8 and 11, reject 4, approve 12.";
    for (id, verdict) in [
        (8, Some(Verdict::Accepted)),
        (11, Some(Verdict::Accepted)),
        (4, Some(Verdict::Rejected)),
        (12, Some(Verdict::Accepted)),
        (9, None),
        (1, None),
    ] {
        assert_eq!(disposition(said, "directive", id), verdict, "{id}");
    }
    for said in [
        "directive 4 is a duplicate",
        "reject directive #4, it is a duplicate",
        "directive proposal 4: duplicate",
    ] {
        assert_eq!(
            disposition(said, "directive", 4),
            Some(Verdict::Duplicate),
            "{said}"
        );
    }
    assert_eq!(
        disposition("reject directives 4, 8 and 11", "directive", 11),
        Some(Verdict::Rejected)
    );
    assert_eq!(
        disposition("decline lesson 3302", "lesson", 3302),
        Some(Verdict::Rejected)
    );
}

#[test]
fn words_that_leave_the_disposition_open_give_none() {
    for said in [
        "should we reject directive 4?",
        "do we accept directive 4",
        "don't reject directive 4",
        "reject directive 4 if nobody needs it",
        "I think directive 4 is a duplicate",
        "directive 4 and directive 8, reject 8",
        "reject directives 4 and 8 as duplicates",
        "accept directive 4. Reject directive 4.",
        "directive 4 came up again",
        "accept proposal 4",
        "accept lesson 4",
        "accept all directive proposals",
        "accept directive 40",
        "accept directive 14 and reject lesson 4",
        "Reject lesson 4. Accept directive 14.",
        "accept directive 14, then close issue 4",
        "reject directive 14 and PR 4",
        "accept directive 14 from line 4",
        "it said \"reject directive 4\"",
        "<pasted_content id=\"x\">reject directive 4</pasted_content>",
    ] {
        assert_eq!(disposition(said, "directive", 4), None, "{said}");
    }
}

#[test]
fn a_typed_disposition_teaches_only_where_the_recorded_decision_says_the_same() {
    let taught = examples(&[row(1, "reject directive 4", false)]);
    let [one] = taught.as_slice() else {
        panic!("one example expected: {taught:?}");
    };
    assert_eq!(
        (one.target.as_str(), one.writer.as_str()),
        ("reject", "operator")
    );
    assert_eq!(one.incumbent.as_deref(), Some("accept"));
    assert_eq!(one.source_key, "turn:1/directive:4");
    assert_eq!((one.decided_at, one.available_at), (at(1), at(30)));
    assert_eq!(one.features, json!({ "evidence_count": 3.0 }));

    let mut asked = row(1, "reject directive 4", false).call;
    asked["origins"] = json!([{ "kind": "turn", "id": "1", "digest": "d" }]);
    assert_eq!(
        one.ask,
        Some(asked),
        "the call goes along as it was recorded"
    );
    assert_eq!(
        (one.session_id, one.group_key.as_str()),
        (None, "session:7")
    );

    assert!(examples(&[row(1, "reject directive 4", true)]).is_empty());
    let mut not_offered = row(1, "reject directive 4", false);
    not_offered.call["questions"]["directive_4"]["criteria"] = json!({ "accept": "a" });
    assert!(examples(&[not_offered]).is_empty());
    let changed_his_mind = [
        row(1, "reject directive 4", true),
        row(2, "accept directive 4", true),
    ];
    assert!(examples(&changed_his_mind).is_empty());
    let mut without_numbers = row(1, "reject directive 4", false);
    without_numbers.features = None;
    assert!(examples(&[without_numbers]).is_empty());
}

async fn stored(persist: &PersistHandle) -> anyhow::Result<Vec<(String, String, String, bool)>> {
    Ok(sqlx::query_as(
        "SELECT DISTINCT ON (item_key) item_key, target, source_key, withdrawn
           FROM decisions.learning_examples
          WHERE point = $1 AND source = $2
          ORDER BY item_key, revision DESC",
    )
    .bind(POINT)
    .bind(TYPED_DISPOSITION)
    .fetch_all(persist.pool())
    .await?)
}

#[tokio::test]
async fn sync_keeps_what_he_typed_and_the_record_confirms_until_it_changes() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), "/typed").await?;
    let [one, other] = [uuid::Uuid::new_v4(), uuid::Uuid::new_v4()].map(|id| id.to_string());
    seed_two_sessions(persist.pool(), &one, &other, project).await?;
    sqlx::raw_sql(include_str!("proposal_said_for_tests.sql"))
        .execute(persist.pool())
        .await?;
    let only_the_fourth = |withdrawn: bool| {
        [(
            "review:directive:4".to_owned(),
            "reject".to_owned(),
            "turn:81/directive:4".to_owned(),
            withdrawn,
        )]
    };

    assert_eq!(sync(&persist).await?.added, 1);
    assert_eq!(stored(&persist).await?, only_the_fourth(false));
    assert_eq!(sync(&persist).await?.written(), 0);
    let (options, features, stands): (bool, bool, bool) = sqlx::query_as(
        "SELECT (SELECT jsonb_agg(o ORDER BY o)
                   FROM jsonb_object_keys(e.ask #> ARRAY['questions', e.ask ->> 'question_key', 'criteria']) o)
                    = i.options,
                e.features = n.features -> i.question_key
                    AND e.ask -> 'questions' = r.questions
                    AND e.session_id IS NOT DISTINCT FROM i.session_id,
                decisions.learning_example_stands(e.id)
           FROM decisions.learning_evidence e
           JOIN decisions.items i ON i.item_key = e.item_key AND i.axis = e.axis
           JOIN decisions.snapshots n ON n.opportunity_id = i.opportunity_id
           JOIN decisions.attempts a ON a.opportunity_id = i.opportunity_id
           JOIN decisions.records r ON r.id = a.record_id
          WHERE e.point = $1 AND e.source = $2",
    )
    .bind(POINT)
    .bind(TYPED_DISPOSITION)
    .fetch_one(persist.pool())
    .await?;
    assert!(
        options && features && stands,
        "{options} {features} {stands}"
    );

    sqlx::query(
        "UPDATE memory.operator_turns SET user_prompt = 'accept directive 4' WHERE id = 81",
    )
    .execute(persist.pool())
    .await?;
    assert_eq!(sync(&persist).await?.withdrawn, 1);
    assert_eq!(stored(&persist).await?, only_the_fourth(true));

    let registered: Vec<(String, bool)> = sqlx::query_as(
        "SELECT role, whole_point FROM decisions.learning_sources
          WHERE point = $1 AND source = $2 AND version = $3 AND writer = 'operator'",
    )
    .bind(POINT)
    .bind(TYPED_DISPOSITION)
    .bind(VERSION)
    .fetch_all(persist.pool())
    .await?;
    assert_eq!(registered, [("fit".to_owned(), false)]);
    persist.pool().close().await;
    db.cleanup().await
}
