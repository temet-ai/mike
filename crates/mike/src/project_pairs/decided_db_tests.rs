use super::*;
use crate::store::persistence::test_support::acquire_ephemeral_db;

const PROJECTS: &str = "INSERT INTO projects.projects (project_path, display_name)
 SELECT '/pairs/' || n, 'pairs' FROM generate_series(1, 4) AS n ORDER BY n
 RETURNING project_uuid";

const SUGGESTED_BY_AN_OLD_BUILD: &str = "INSERT INTO decisions.records
        (point, mode, question_set, question_set_hash, model_requested, state, questions, request_body,
         outcome, applied, composed)
 SELECT 'project_merge', 'on', 'project_merge_v1', 'h', 'm', '{}', '{}', '{}', 'ok', 'suggested',
        jsonb_build_object('verdict', jsonb_build_object('source_project_id', a.id,
                                                         'target_project_id', b.id))
   FROM projects.projects a, projects.projects b
  WHERE a.project_uuid = $1 AND b.project_uuid = $2";

async fn decide(
    persist: &PersistHandle,
    (source, other): (Uuid, Uuid),
    decision: &str,
) -> anyhow::Result<String> {
    let pair = PairFacts::read(persist, &source.to_string(), other)
        .await?
        .ok_or_else(|| anyhow::anyhow!("{source} is not known"))?;
    pair.keep(persist, decision, WEB_APP).await?;
    Ok(pair.mikes_answer)
}

#[tokio::test]
async fn what_was_shown_is_read_from_the_database_and_a_removed_decision_is_taken_back()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let made: Vec<Uuid> = sqlx::query_scalar(PROJECTS)
        .fetch_all(persist.pool())
        .await?;
    let listed = offers::Offer {
        suggestion: project_merge_suggest::Suggestion {
            source_path: "/pairs/2".to_owned(),
            target_uuid: made[0],
            target_path: "/pairs/1".to_owned(),
            probability: 0.9,
            because: None,
        },
        pair_key: rules::pair_key(made[1], made[0]),
        version: "project_merge_v1/another-machine".to_owned(),
        attempt_id: None,
    };
    offers::keep(&persist, std::slice::from_ref(&listed)).await?;
    offers::keep(&persist, &[listed]).await?;
    sqlx::query(SUGGESTED_BY_AN_OLD_BUILD)
        .bind(made[2])
        .bind(made[0])
        .execute(persist.pool())
        .await?;

    let first = decide(&persist, (made[0], made[1]), DIFFERENT).await?;
    let old = decide(&persist, (made[0], made[2]), DIFFERENT).await?;
    let never = decide(&persist, (made[0], made[3]), DIFFERENT).await?;
    assert_eq!(
        [first.as_str(), old.as_str(), never.as_str()],
        ["shown", UNKNOWN, NOT_SHOWN]
    );
    let offered: i64 = sqlx::query_scalar("SELECT count(*) FROM projects.pair_offers")
        .fetch_one(persist.pool())
        .await?;
    assert_eq!(offered, 1, "the same list twice is one offer");

    assert_eq!(sync(&persist).await?.added, 3);
    let usable: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM decisions.learning_evidence WHERE point = 'project_merge'",
    )
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(usable, 0, "nobody can show who decided");
    sqlx::query("DELETE FROM projects.pair_decisions WHERE mikes_answer = 'not_shown'")
        .execute(persist.pool())
        .await?;
    let again = sync(&persist).await?;
    assert_eq!((again.withdrawn, again.unchanged), (1, 2));
    persist.pool().close().await;
    db.cleanup().await
}
