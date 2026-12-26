use uuid::Uuid;

use super::*;
use crate::project_pairs::rules::pair_key;
use crate::store::persistence::test_support::TestDb;

#[tokio::test]
async fn every_new_pair_gets_one_draw_and_a_pair_that_was_asked_about_gets_none()
-> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let db = server.acquire().await?;
    let persist = db.persist().await?;
    let keys: Vec<String> = (0..300)
        .map(|_| pair_key(Uuid::new_v4(), Uuid::new_v4()))
        .collect();
    let (listed, new) = keys.split_at(150);
    sqlx::query(
        "INSERT INTO projects.pair_offers (pair_key, version) SELECT unnest($1::text[]), 'test'",
    )
    .bind(listed)
    .execute(persist.pool())
    .await?;

    let held = held_among(&persist, &keys).await?;
    assert!(listed.iter().all(|key| !held.contains(key)));
    assert!(!held.is_empty() && held.len() < new.len());
    assert_eq!(held_among(&persist, &keys).await?, held);
    let chances: Vec<Option<f64>> = sqlx::query_scalar(
        "SELECT DISTINCT chance FROM projects.pair_samples WHERE pair_key = ANY($1)",
    )
    .bind(new)
    .fetch_all(persist.pool())
    .await?;
    assert_eq!(chances, [Some(CHANCE)]);

    sqlx::query(
        "UPDATE projects.pair_samples SET held_until = now() WHERE pair_key = ANY($1) AND is_held",
    )
    .bind(new)
    .execute(persist.pool())
    .await?;
    assert!(held_among(&persist, &keys).await?.is_empty());
    db.cleanup().await
}
