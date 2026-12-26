use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::evidence_store::{Today, evidence, known_for_benchmarks};
use super::example::NewExample;
use super::example_store::upsert_examples;
use super::run_store::Asked;
use crate::store::persistence::test_support::TestDb;
use crate::store::persistence::test_support::seed::seed_project;

struct Kept<'a> {
    item: &'a str,
    session: Option<i64>,
    asked_at: DateTime<Utc>,
    options: Value,
    answerer: &'a str,
    answer: &'a str,
    variant: &'a str,
}

const A_KEPT_CALL: &str = "WITH due AS (
    INSERT INTO decisions.opportunities
           (id, point, variant, subject_key, group_key, eligibility, session_id, first_asked_at,
            known_until)
    VALUES (gen_random_uuid(), 'a_point', $7, $1, $1, 'eligible', $2, $3, $3)
    RETURNING id
), item AS (
    INSERT INTO decisions.items
           (opportunity_id, question_key, axis, item_key, position, target_type, options)
    SELECT id, 'which', 'which', $1, 0, 'choice', $4 FROM due
    RETURNING id, opportunity_id
), attempt AS (
    INSERT INTO decisions.attempts
           (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at)
    SELECT gen_random_uuid(), id, 'active', 'fresh', 'answered', $5, 'r', $3 FROM due
    RETURNING id, opportunity_id
)
INSERT INTO decisions.attempt_answers (attempt_id, item_id, opportunity_id, method, decides, answer)
SELECT attempt.id, item.id, item.opportunity_id, 'outside_model', true, $6 FROM attempt, item";

async fn keep(pool: &PgPool, kept: &Kept<'_>) -> anyhow::Result<()> {
    sqlx::query(A_KEPT_CALL)
        .bind(kept.item)
        .bind(kept.session)
        .bind(kept.asked_at)
        .bind(&kept.options)
        .bind(kept.answerer)
        .bind(kept.answer)
        .bind(kept.variant)
        .execute(pool)
        .await?;
    Ok(())
}

async fn session(pool: &PgPool, project: i64, resolution: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO sessions.sessions
                (session_uuid, project_id, project_resolution, first_seen, last_seen)
         VALUES (gen_random_uuid(), $1, $2, now(), now())
         RETURNING id",
    )
    .bind(project)
    .bind(resolution)
    .fetch_one(pool)
    .await?)
}

fn example(item: &str, at: DateTime<Utc>) -> NewExample {
    NewExample {
        point: "a_point".to_owned(),
        variant: "v1".to_owned(),
        axis: "which".to_owned(),
        item_key: item.to_owned(),
        group_key: item.to_owned(),
        session_id: None,
        decided_at: at,
        available_at: at,
        features: json!({"opt/a/fit": 0.2, "opt/b/fit": 0.4}),
        target: "a".to_owned(),
        incumbent: None,
        ask: None,
        writer: "operator".to_owned(),
        source: "review".to_owned(),
        source_version: 1,
        source_key: item.to_owned(),
    }
}

async fn keep_all(
    pool: &PgPool,
    at: DateTime<Utc>,
    in_merged: i64,
    unresolved: i64,
) -> anyhow::Result<()> {
    let jev = |item, answer| Kept {
        item,
        session: None,
        asked_at: at,
        options: json!(["b", "a"]),
        answerer: "typesafe/jev-1.14",
        answer,
        variant: "v1",
    };
    let calls = [
        Kept {
            session: Some(in_merged),
            ..jev("case:1", "a")
        },
        Kept {
            session: Some(unresolved),
            asked_at: at - Duration::hours(3),
            ..jev("case:2", "a")
        },
        jev("case:3", "a"),
        Kept {
            asked_at: at + Duration::seconds(5),
            options: json!(["a", "b"]),
            ..jev("case:3", "b")
        },
        Kept {
            answerer: "code_rule",
            ..jev("case:4", "a")
        },
        Kept {
            variant: "v2",
            ..jev("case:5", "a")
        },
    ];
    for call in &calls {
        keep(pool, call).await?;
    }
    Ok(())
}

#[tokio::test]
async fn benchmark_keys_join_only_the_same_item_question_set_and_moment() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let persist = db.persist().await?;
    let pool = persist.pool();
    let (kept_project, merged) = (
        seed_project(pool, "/a").await?,
        seed_project(pool, "/b").await?,
    );
    sqlx::query(
        "UPDATE projects.projects SET merged_into_id = $1, merged_at = now() WHERE id = $2",
    )
    .bind(kept_project)
    .bind(merged)
    .execute(pool)
    .await?;
    let in_merged = session(pool, merged, "git").await?;
    let unresolved = session(pool, kept_project, "unresolved").await?;
    let at = Utc::now() - Duration::days(2);
    keep_all(pool, at, in_merged, unresolved).await?;
    sqlx::query(
        "INSERT INTO decisions.learning_sources
                (point, source, version, writer, role, observes, reason, whole_point)
         VALUES ('a_point', 'review', 1, 'operator', 'fit', 'a test event', 'a test', true)",
    )
    .execute(pool)
    .await?;
    let recalled = format!("recall:{merged}/deploys");
    let items = ["case:1", "case:2", "case:3", "case:4", "case:5", &recalled];
    let mut examples: Vec<NewExample> = items.iter().map(|item| example(item, at)).collect();
    examples[2].group_key = "lesson_family:41".to_owned();
    upsert_examples(&persist, &examples).await?;
    let asked = Asked {
        point: "a_point".to_owned(),
        variant: "v1".to_owned(),
        axis: "which".to_owned(),
        newest_example: 0,
    };

    let rows = evidence(&persist, &asked, &Today::default(), false).await?;
    let known = known_for_benchmarks(&persist, &asked).await?;
    let of = |item: &str| {
        let row = rows.iter().find(|row| row.item_key == item);
        row.and_then(|row| Some((row, known.known(row.id)?)))
            .ok_or_else(|| anyhow::anyhow!("{item} is not there"))
    };

    let (first, one) = of("case:1")?;
    assert_eq!(
        (one.project, one.jev.as_deref()),
        (Some(kept_project), Some("a"))
    );
    assert_eq!(
        first.offered,
        Some(json!({"type": "choice", "options": ["b", "a"]}))
    );
    let (_, one) = of("case:2")?;
    assert_eq!((one.project, &one.jev, &one.catalog), (None, &None, &None));
    assert!(one.jev_at_another_moment);
    let (_, twice) = of("case:3")?;
    assert_eq!((twice.lesson, &twice.jev), (Some(41), &None));
    assert!(twice.jev_disagrees && twice.catalog.is_some());
    let (_, by_rule) = of("case:4")?;
    assert_eq!(by_rule.jev, None);
    assert_eq!(by_rule.catalog, twice.catalog);
    let (other_questions, one) = of("case:5")?;
    assert_eq!((&other_questions.offered, &one.jev), (&None, &None));
    assert!(!one.jev_at_another_moment);
    assert_eq!(of(&recalled)?.1.project, Some(kept_project));
    db.cleanup().await?;
    Ok(())
}
