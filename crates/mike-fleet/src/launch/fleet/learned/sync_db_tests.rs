use serde_json::json;

use super::*;
use crate::launch::fleet::decisions::test_support::{DecisionsFixture, shared_db};
use crate::launch::fleet::learned::Features;
use crate::store::persistence::fleet::NewTreeChange;

const LOCKED: &str = "error: the build folder lock is held by another process";

async fn checked(fx: &DecisionsFixture, state: &str, exit: i32) -> anyhow::Result<i64> {
    let output = if exit == 0 { "" } else { LOCKED };
    let id = fx
        .handle
        .fleet()
        .begin_tree_check(&fx.run, state, "make check", "worker-T1")
        .await?;
    fx.handle
        .fleet()
        .finish_tree_check(id, Some(exit), output, Some(state))
        .await?;
    Ok(id)
}

async fn targets(fx: &DecisionsFixture, receipt: i64) -> anyhow::Result<Vec<(i32, String, bool)>> {
    Ok(sqlx::query_as(
        "SELECT revision, target, withdrawn FROM decisions.learning_examples
          WHERE point = 'fleet_triage' AND item_key = $1 ORDER BY revision",
    )
    .bind(format!("receipt:{receipt}"))
    .fetch_all(fx.handle.pool())
    .await?)
}

#[tokio::test]
async fn sync_settles_a_rerun_once_and_takes_it_back_when_the_evidence_changes()
-> anyhow::Result<()> {
    let Some(fx) = DecisionsFixture::boot(json!({})).await? else {
        return Ok(());
    };
    let failed = checked(&fx, "same", 1).await?;
    let failed_again = checked(&fx, "other", 1).await?;
    let passed = checked(&fx, "other", 0).await?;
    sqlx::query("UPDATE launch.tree_checks SET state = 'same', state_after = 'same' WHERE id = $1")
        .bind(failed_again)
        .execute(fx.handle.pool())
        .await?;
    sqlx::query("UPDATE launch.tree_checks SET state = 'same', state_after = 'same' WHERE id = $1")
        .bind(passed)
        .execute(fx.handle.pool())
        .await?;

    let first = sync(&fx.handle).await?;
    let again = sync(&fx.handle).await?;
    assert!(first.added >= 1);
    assert_eq!(again.written(), 0);
    assert!(targets(&fx, failed).await?.is_empty());
    assert_eq!(
        targets(&fx, failed_again).await?,
        [(1, "retry".to_owned(), false)]
    );
    let excluded: Vec<(String, String)> = sqlx::query_as(
        "SELECT state, value FROM decisions.evidence WHERE point = 'fleet_triage' AND item_key = $1",
    )
    .bind(format!("receipt:{failed}"))
    .fetch_all(fx.handle.pool())
    .await?;
    assert_eq!(excluded, [("excluded".to_owned(), "retry".to_owned())]);

    fx.handle
        .fleet()
        .insert_tree_changes(
            &fx.run,
            &[NewTreeChange {
                path: "docs/guide.md".into(),
                change: "modified".into(),
                content_sha: None,
            }],
        )
        .await?;
    sqlx::query(
        "UPDATE launch.tree_changes t SET seen_at = f.finished_at + (n.started_at - f.finished_at) / 2
           FROM launch.tree_checks f, launch.tree_checks n
          WHERE t.run_id = $1 AND f.id = $2 AND n.id = $3",
    )
    .bind(&fx.run)
    .bind(failed_again)
    .bind(passed)
    .execute(fx.handle.pool())
    .await?;
    let later = sync(&fx.handle).await?;
    assert_eq!(later.withdrawn, 1);
    let kept = targets(&fx, failed_again).await?;
    assert_eq!(kept.last().map(|(_, _, withdrawn)| *withdrawn), Some(true));
    fx.finish().await
}

async fn settled_by_a_rerun(fx: &DecisionsFixture) -> anyhow::Result<i64> {
    let failed = checked(fx, "same", 1).await?;
    let passed = checked(fx, "other", 0).await?;
    sqlx::query("UPDATE launch.tree_checks SET state = 'same', state_after = 'same' WHERE id = $1")
        .bind(passed)
        .execute(fx.handle.pool())
        .await?;
    Ok(failed)
}

#[tokio::test]
async fn a_check_names_every_seat_of_its_run_and_goes_when_one_is_left_out() -> anyhow::Result<()> {
    let Some(fx) = DecisionsFixture::boot(json!({})).await? else {
        return Ok(());
    };
    let failed = settled_by_a_rerun(&fx).await?;
    assert_eq!(sync(&fx.handle).await?.added, 1);
    let (example, named): (i64, i64) = sqlx::query_as(
        "SELECT e.id, count(*)
           FROM decisions.learning_examples e
          CROSS JOIN LATERAL jsonb_to_recordset(e.origins) AS o (kind text, id bigint)
           JOIN sessions.sessions s ON o.kind = 'session' AND s.id = o.id
          WHERE e.item_key = $1 AND s.session_uuid = ANY ($2)
          GROUP BY e.id",
    )
    .bind(format!("receipt:{failed}"))
    .bind(vec![fx.coordinator, fx.worker, fx.peer])
    .fetch_one(fx.handle.pool())
    .await?;
    assert_eq!(named, 3);
    let stands = async || -> anyhow::Result<bool> {
        Ok(
            sqlx::query_scalar("SELECT decisions.learning_example_stands($1)")
                .bind(example)
                .fetch_one(fx.handle.pool())
                .await?,
        )
    };
    assert!(stands().await?);

    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('a test', '{}', '{}', 'a test') RETURNING id)
         INSERT INTO eval.population_exclusions (session_id, reason, import_batch_id)
         SELECT s.id, 'scratch_project', batch.id
           FROM sessions.sessions s, batch WHERE s.session_uuid = $1",
    )
    .bind(fx.peer)
    .execute(fx.handle.pool())
    .await?;
    assert!(!stands().await?);
    let refused = sync(&fx.handle).await?;
    assert_eq!((refused.written(), refused.refused), (0, 1));
    fx.finish().await
}

fn given(source: &str, incumbent: Option<&str>) -> Option<Value> {
    let origin = ORIGINS.iter().find(|origin| origin.source == source)?;
    let at = DateTime::UNIX_EPOCH;
    let case = Case {
        axis: "a_question",
        item: "receipt:1".to_owned(),
        group: "fleet:run".to_owned(),
        session_id: Some(7),
        decided_at: at,
        known_at: at,
        features: Features::default(),
        target: "yes".to_owned(),
        incumbent: incumbent.map(str::to_owned),
        ask: Some(json!({"state": {"output": "words"}, "questions": {}})),
        event: "receipt:2".to_owned(),
    };
    example(origin, case, &[]).ask
}

#[test]
fn a_text_is_handed_over_only_when_todays_model_still_has_to_answer() {
    let rows = json!([origin_there("session", 7)]);
    let open = given(triage::SOURCE, None).unwrap_or_default();
    assert_eq!(open["state"]["output"], "words");
    assert_eq!(open["origins"], rows);
    let only_rows = Some(json!({ "origins": rows }));
    assert_eq!(given(triage::SOURCE, Some("retry")), only_rows);
    assert_eq!(given(stop::SOURCE, None), only_rows, "only reviewed");
}

#[test]
fn every_origin_is_registered_as_a_source() {
    let migration = concat!(
        include_str!(
            "../../../../../mike-base/src/store/persistence/migrations/20270101004000_fleet_learning_sources.sql"
        ),
        include_str!(
            "../../../../../mike-base/src/store/persistence/migrations/20270101012500_fleet_stop_own_work.sql"
        )
    );
    for origin in ORIGINS {
        assert!(
            migration.contains(&format!("'{}'", origin.source)),
            "{} has no row in decisions.learning_sources",
            origin.source
        );
    }
}

#[tokio::test]
async fn every_fleet_point_takes_blind_answers_and_only_whole_sources_stand_alone()
-> anyhow::Result<()> {
    let Some(handle) = shared_db().await? else {
        return Ok(());
    };
    let blind: Vec<String> = sqlx::query_scalar(
        "SELECT point FROM decisions.learning_sources
          WHERE source = 'blind_check' AND role = 'fit' AND whole_point",
    )
    .fetch_all(handle.pool())
    .await?;
    for origin in ORIGINS {
        assert!(blind.contains(&origin.point.to_owned()), "{}", origin.point);
    }
    for point in ["fleet_commit_message", "code_finding_keep"] {
        assert!(blind.contains(&point.to_owned()), "{point}");
    }
    let alone: Vec<String> = sqlx::query_scalar(
        "SELECT source FROM decisions.learning_sources
          WHERE source = ANY ($1) AND role = 'fit' AND whole_point",
    )
    .bind(ORIGINS.map(|origin| origin.source.to_owned()).to_vec())
    .fetch_all(handle.pool())
    .await?;
    assert_eq!(alone, Vec::<String>::new());
    let mut teach: Vec<String> = sqlx::query_scalar(
        "SELECT source FROM decisions.learning_sources WHERE source = ANY ($1) AND role = 'fit'",
    )
    .bind(ORIGINS.map(|origin| origin.source.to_owned()).to_vec())
    .fetch_all(handle.pool())
    .await?;
    teach.sort();
    let mut handed_over: Vec<&str> = ORIGINS
        .iter()
        .filter(|origin| origin.teaches)
        .map(|origin| origin.source)
        .collect();
    handed_over.sort_unstable();
    assert_eq!(teach, handed_over);
    Ok(())
}
