use serde_json::json;

use super::*;
use crate::launch::fleet::decisions::commit_message::DESCRIBES;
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

fn reworded(sha: &str, session: i64) -> Case {
    let at = Utc::now() - Duration::days(1);
    Case {
        axis: DESCRIBES,
        item: format!("commit:{sha}"),
        group: format!("session:{session}"),
        session_id: Some(session),
        decided_at: at,
        known_at: at,
        features: Features::default().flag("is_vague", true),
        target: "false".to_owned(),
        incumbent: Some("true".to_owned()),
        ask: None,
        event: format!("rewording:{sha}"),
    }
}

#[tokio::test]
async fn a_label_goes_only_where_its_commit_was_read_again_and_shows_it_no_more()
-> anyhow::Result<()> {
    let Some(fx) = DecisionsFixture::boot(json!({})).await? else {
        return Ok(());
    };
    let session = fx
        .handle
        .resolve_session_db_id(&fx.worker.to_string())
        .await?
        .ok_or_else(|| anyhow::anyhow!("the worker has no session"))?;
    let origin = ORIGINS
        .iter()
        .find(|origin| origin.source == rewritten::REWORDED)
        .ok_or_else(|| anyhow::anyhow!("no such origin"))?;
    let [here, elsewhere] = ["here", "elsewhere"].map(|place| format!("{place}-{}", fx.run));
    let examples = [&here, &elsewhere].map(|sha| example(origin, reworded(sha, session), &[]));
    assert_eq!(upsert_examples(&fx.handle, &examples).await?.added, 2);
    let scope = SyncScope {
        point: origin.point.to_owned(),
        source: origin.source.to_owned(),
        source_version: origin.version,
        since: Utc::now() - Duration::days(3),
    };
    let read_here = BTreeSet::from([format!("commit:{here}")]);
    let still_shown = no_longer_shown(&fx.handle, &scope, &read_here, &examples).await?;
    assert!(still_shown.is_empty());

    let gone = no_longer_shown(&fx.handle, &scope, &read_here, &[]).await?;
    assert_eq!(fx.handle.fleet().withdraw_learned(&gone).await?, 1);
    let both = [&here, &elsewhere].map(|sha| format!("commit:{sha}"));
    let left = fx.handle.fleet().learned_from(&scope, &both).await?;
    let items: Vec<&str> = left.iter().map(|(_, item, _)| item.as_str()).collect();
    assert_eq!(items, [both[1].as_str()]);
    let again = upsert_examples(&fx.handle, &examples).await?;
    assert_eq!((again.revised, again.unchanged), (1, 1));
    fx.finish().await
}

async fn text_and_why(
    fx: &DecisionsFixture,
    example: i64,
) -> anyhow::Result<(Option<String>, Option<String>)> {
    Ok(sqlx::query_as(
        "SELECT ask #>> '{state,text}', erased_why FROM decisions.learning_texts WHERE example_id = $1",
    )
    .bind(example)
    .fetch_one(fx.handle.pool())
    .await?)
}

#[tokio::test]
async fn a_withdrawal_erases_the_text_at_once_and_leaves_the_others() -> anyhow::Result<()> {
    let Some(fx) = DecisionsFixture::boot(json!({})).await? else {
        return Ok(());
    };
    let session = fx
        .handle
        .resolve_session_db_id(&fx.worker.to_string())
        .await?
        .ok_or_else(|| anyhow::anyhow!("the worker has no session"))?;
    let origin = ORIGINS
        .iter()
        .find(|origin| origin.source == rewritten::REWORDED)
        .ok_or_else(|| anyhow::anyhow!("no such origin"))?;
    let given = ["gone", "stays", "later"].map(|item| {
        let mut one = example(
            origin,
            reworded(&format!("{item}-{}", fx.run), session),
            &[],
        );
        one.ask = Some(made_from(
            json!({"state": {"text": item}, "questions": {}}),
            [origin_there("session", session)],
        ));
        one
    });
    assert_eq!(upsert_examples(&fx.handle, &given[..2]).await?.added, 2);
    let mut ids = Vec::new();
    for one in &given[..2] {
        let id: i64 =
            sqlx::query_scalar("SELECT id FROM decisions.learning_examples WHERE item_key = $1")
                .bind(&one.item_key)
                .fetch_one(fx.handle.pool())
                .await?;
        ids.push(id);
    }
    let erased = (None, Some("withdrawn".to_owned()));
    let kept = (Some("stays".to_owned()), None);

    assert_eq!(fx.handle.fleet().withdraw_learned(&ids[..1]).await?, 1);
    assert_eq!(text_and_why(&fx, ids[0]).await?, erased);
    assert_eq!(text_and_why(&fx, ids[1]).await?, kept);

    assert_eq!(upsert_examples(&fx.handle, &given[2..]).await?.added, 1);
    assert_eq!(text_and_why(&fx, ids[0]).await?, erased);
    assert_eq!(text_and_why(&fx, ids[1]).await?, kept);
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
    assert_eq!(given(stop::OWN_WORK, None), only_rows, "only reviewed");
}

#[test]
fn every_origin_is_registered_as_a_source() {
    let migration = concat!(
        include_str!(
            "../../../../../mike-base/src/store/persistence/migrations/20270101004000_fleet_learning_sources.sql"
        ),
        include_str!(
            "../../../../../mike-base/src/store/persistence/migrations/20270101012500_fleet_stop_own_work.sql"
        ),
        include_str!(
            "../../../../../mike-base/src/store/persistence/migrations/20270101020104_fleet_outcome_sources.sql"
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
async fn a_replaced_source_stays_on_record_and_teaches_nothing() -> anyhow::Result<()> {
    let Some(handle) = shared_db().await? else {
        return Ok(());
    };
    let retired: Vec<(String, String, bool, String)> = sqlx::query_as(
        "SELECT source, role, whole_point, reason FROM decisions.learning_sources
          WHERE point = 'fleet_effort' AND source LIKE 'fleet_step_%'
            AND source <> 'fleet_step_outcome_v1'
          ORDER BY source",
    )
    .fetch_all(handle.pool())
    .await?;
    let sources: Vec<&str> = retired.iter().map(|(source, ..)| source.as_str()).collect();
    assert_eq!(sources, ["fleet_step_landed_v1", "fleet_step_released_v1"]);
    for (source, role, whole_point, reason) in &retired {
        assert_eq!((role.as_str(), *whole_point), ("review", false), "{source}");
        assert!(reason.starts_with("Retired: "), "{source}: {reason}");
        assert!(ORIGINS.iter().all(|origin| origin.source != source));
    }
    Ok(())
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
