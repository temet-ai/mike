use super::*;
use crate::store::persistence::test_support::TestDb;

async fn taught_by_two_decisions(persist: &PersistHandle) -> anyhow::Result<Vec<NewExample>> {
    let item_key = format!("proposal:{}", uuid::Uuid::new_v4());
    let mut tx = persist.pool().begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(include_str!("sql/two_decisions_for_tests.sql"))
        .bind(&item_key)
        .execute(&mut *tx)
        .await?;
    let rows: Vec<DecidedRow> = sqlx::query_as(include_str!("sql/decided.sql"))
        .bind(Utc::now() - LOOK_BACK)
        .bind(vec![relate_pick::POINT.to_owned()])
        .bind(vec![BLIND_CHECK.to_owned(), OPERATOR_PLACEMENT.to_owned()])
        .fetch_all(&mut *tx)
        .await?;
    tx.rollback().await?;
    Ok(rows
        .iter()
        .filter(|row| row.item_key == item_key)
        .filter_map(of_decided)
        .collect())
}

#[tokio::test]
async fn a_blind_check_teaches_only_with_the_decision_that_was_drawn() -> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let db = server.acquire().await?;
    let taught = taught_by_two_decisions(&db.persist().await?).await?;
    let of = |axis: &str, source: &str| -> Vec<(&str, &Value)> {
        taught
            .iter()
            .filter(|example| example.axis == axis && example.source == source)
            .map(|example| (example.target.as_str(), &example.features))
            .collect()
    };

    let first_documents = json!({ "opt/rules/shown-1.md/closeness": 0.5, "opt/none/is_none": 1 });
    assert_eq!(of("covered_by", BLIND_CHECK), [("none", &first_documents)]);
    assert_eq!(
        of("home", BLIND_CHECK),
        [("rule", &json!({ "decision": 1 }))],
        "a check that cannot be found teaches nothing"
    );
    assert_eq!(
        of("home", OPERATOR_PLACEMENT),
        [("memory", &json!({ "decision": 2 }))],
        "any other source still speaks of the newest decision"
    );
    db.cleanup().await
}
