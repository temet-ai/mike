use chrono::Duration;

use super::super::Pass;
use super::*;
use crate::lesson_cache::selection_model::{Cut, Cuts, INPUTS, Priors, SelectionModel};
use crate::lesson_use::standing::Learnt;
use crate::lesson_use::sync::VARIANT;
use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;

async fn after(f: &SituationFixture, mut tick: Tick, now: DateTime<Utc>) -> anyhow::Result<i64> {
    refresh(&f.handle, &mut tick, (now, true)).await;
    if let Tick::Ran(pass) = &tick {
        anyhow::ensure!(!pass.database_failed, "the pass failed: {:?}", pass.error);
    }
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM memory.lesson_selection_fits")
            .fetch_one(f.handle.pool())
            .await?,
    )
}

async fn many_receipts(f: &SituationFixture, sessions: i32) -> anyhow::Result<()> {
    receipts_of(f, "Run `scripts/cx` for every build", (1, sessions)).await
}

async fn receipts_of(
    f: &SituationFixture,
    text: &str,
    (applied_of_three, sessions): (i32, i32),
) -> anyhow::Result<()> {
    let lesson = f.lesson(text).await?;
    sqlx::query(
        "WITH family AS (
             INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
             SELECT gen_random_uuid(), $2, now(), now() FROM generate_series(1, $4)
             RETURNING id),
         item AS (
             INSERT INTO memory.supplied_items
                    (session_id, request_id, item_kind, lesson_id, route, item_text, supplied_at)
             SELECT id, $1, 'lesson', $3, 'tether', $5,
                    now() - (1 + row_number() OVER (ORDER BY id) * 40.0 / $4) * interval '1 day'
               FROM family
             RETURNING id, supplied_at),
         at_random AS (
             SELECT *, row_number() OVER (ORDER BY md5(id::text)) * 3 <= $4 * $6 AS applied FROM item)
         INSERT INTO decisions.lesson_receipts
                (supplied_item_id, revision, verdict, applicable, both_ways, available_at, writer, source,
                 source_key, exposed_at)
         SELECT id, 1, CASE WHEN applied THEN 'used' ELSE 'not_applicable' END, applied, true,
                supplied_at + interval '1 hour', 'session', 'lesson_action_v1', 'tool:' || id,
                supplied_at
           FROM at_random",
    )
    .bind(f.requests[0])
    .bind(f.project)
    .bind(lesson)
    .bind(sessions)
    .bind(text)
    .bind(applied_of_three)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn new_receipts_give_one_fit_and_an_unchanged_sweep_gives_none() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let (ran, now) = (Tick::Ran(Pass::default()), Utc::now());
    assert_eq!(after(&f, ran.clone(), now).await?, 0, "no receipt yet");

    many_receipts(&f, 900).await?;
    assert_eq!(after(&f, Tick::NoClient, now).await?, 0);
    assert_eq!(after(&f, ran.clone(), now).await?, 1);
    let (decision, families): (String, i64) = sqlx::query_as(
        "SELECT decision, (report -> 'train' ->> 'families')::bigint
           FROM memory.lesson_selection_fits",
    )
    .fetch_one(f.handle.pool())
    .await?;
    assert_eq!(
        decision, "kept_what_runs",
        "nothing tells its sessions apart"
    );
    assert!(families > 200, "{families}");
    let records: i64 = sqlx::query_scalar("SELECT count(*) FROM memory.lesson_receipt_records")
        .fetch_one(f.handle.pool())
        .await?;
    assert_eq!(records, 1);
    let kept: (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(DISTINCT item_key) FROM decisions.learning_examples
          WHERE point = 'lesson_supply' AND variant = $1",
    )
    .bind(VARIANT)
    .fetch_one(f.handle.pool())
    .await?;
    assert_eq!(kept.1, 900);
    assert_eq!(kept.0, 1_200, "whether it was used is known for a third");

    let later = now + Duration::hours(3);
    assert_eq!(after(&f, ran.clone(), later).await?, 1, "nothing is new");
    many_receipts(&f, 1).await?;
    assert_eq!(
        after(&f, ran.clone(), now + Duration::minutes(30)).await?,
        1,
        "at most one fit an hour"
    );
    assert_eq!(after(&f, ran, later).await?, 2);
    f.db.cleanup().await
}

#[tokio::test]
async fn a_fit_on_a_few_dozen_sessions_is_in_force_at_once_until_a_newer_one_takes_its_place()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let (ran, now) = (Tick::Ran(Pass::default()), Utc::now());
    receipts_of(&f, "Run `scripts/cx` for every build", (3, 30)).await?;
    receipts_of(&f, "Ask before a paid call", (0, 30)).await?;
    assert_eq!(after(&f, ran.clone(), now).await?, 1);
    let running = || async { f.handle.lessons().selection_in_force().await };
    let first = running().await?.map(|fit| fit.fit_id);
    assert!(first.is_some());

    receipts_of(&f, "Ask before a paid call", (0, 5)).await?;
    assert_eq!(after(&f, ran, now + Duration::hours(3)).await?, 2);
    let second = running().await?.map(|fit| fit.fit_id);
    assert!(second > first, "{second:?} after {first:?}");
    let fits = f.handle.lessons().selection_fits(5).await?;
    let gone: Vec<_> = fits
        .iter()
        .map(|fit| fit.taken_back_why.as_deref())
        .collect();
    assert_eq!(gone, [None, Some("a newer fit took its place")]);
    assert_eq!(fits[0].compared_with_id, first);
    f.db.cleanup().await
}

#[tokio::test]
async fn switched_off_nothing_is_fitted_and_the_counts_of_each_lesson_go_on() -> anyhow::Result<()>
{
    let f = SituationFixture::isolated().await?;
    many_receipts(&f, 200).await?;
    refresh(
        &f.handle,
        &mut Tick::Ran(Pass::default()),
        (Utc::now(), false),
    )
    .await;
    let counted: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM memory.lesson_selection_fits),
                (SELECT count(*) FROM memory.lesson_receipt_records)",
    )
    .fetch_one(f.handle.pool())
    .await?;
    assert_eq!(counted, (0, 1));
    f.db.cleanup().await
}

async fn in_force_and_learnt_from_everything(f: &SituationFixture) -> anyhow::Result<i64> {
    in_force_without(f, None).await
}

async fn in_force_without(f: &SituationFixture, unlisted: Option<i64>) -> anyhow::Result<i64> {
    let cut = Cut {
        hold_below: Some(0.1),
        keep_from: None,
    };
    let cuts = Cuts {
        warm: cut,
        cold: cut,
    };
    let model = SelectionModel::new(vec![0.1; INPUTS], None, Priors::EVEN, cuts);
    let known_at = f.database_now().await?;
    let evidence = f.rebuilt().await?;
    let found = examples(&evidence, known_at);
    let row = FitRow {
        known_at,
        manifest: manifest(&found),
        decision: ACTIVATED,
        reason: "a test".to_owned(),
        compared_with: None,
        model: Some(to_value(model)?),
        report: serde_json::json!({}),
        retired: Vec::new(),
        learnt_from: found
            .iter()
            .filter(|case| Some(case.session_id) != unlisted)
            .map(Learnt::of)
            .collect(),
        exclusions_known: evidence.basis.exclusions,
    };
    f.put_in_force(&row).await
}

async fn in_force_after(f: &SituationFixture, fits: bool) -> anyhow::Result<Option<i64>> {
    let mut tick = Tick::Ran(Pass::default());
    refresh(&f.handle, &mut tick, (Utc::now(), fits)).await;
    if let Tick::Ran(pass) = &tick {
        anyhow::ensure!(!pass.database_failed, "the pass failed: {:?}", pass.error);
    }
    let running = f.handle.lessons().selection_in_force().await?;
    Ok(running.map(|running| running.fit_id))
}

#[tokio::test]
async fn a_damaged_fit_goes_out_and_the_same_evidence_is_fitted_again() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    many_receipts(&f, 60).await?;
    let fit = in_force_and_learnt_from_everything(&f).await?;
    assert_eq!(in_force_after(&f, true).await?, Some(fit));
    sqlx::query(
        "UPDATE memory.lesson_selection_fits
            SET model = jsonb_set(model, '{cuts,warm,hold_below}', '\"low\"')",
    )
    .execute(f.handle.pool())
    .await?;

    assert_eq!(in_force_after(&f, true).await?, None);

    let fits: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT decision, taken_back_why FROM memory.lesson_selection_fits ORDER BY id",
    )
    .fetch_all(f.handle.pool())
    .await?;
    assert_eq!(fits.len(), 2, "no new receipt was needed: {fits:?}");
    let why = fits[0].1.as_deref().unwrap_or_default();
    assert!(why.contains("its stored model cannot be used"), "{why}");
    assert_eq!(fits[1], ("kept_what_runs".to_owned(), None));
    assert_eq!(in_force_after(&f, true).await?, None);
    let again: i64 = sqlx::query_scalar("SELECT count(*) FROM memory.lesson_selection_fits")
        .fetch_one(f.handle.pool())
        .await?;
    assert_eq!(again, 2, "and it is fitted once, not at every pass");
    f.db.cleanup().await
}

async fn cases_a_trainer_can_read(f: &SituationFixture) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(DISTINCT item_key) FROM decisions.learning_evidence
          WHERE point = 'lesson_supply' AND variant = $1",
    )
    .bind(VARIANT)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn cases_that_stand(f: &SituationFixture) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(DISTINCT item_key) FROM decisions.learning_evidence
          WHERE point = 'lesson_supply' AND variant = $1
            AND decisions.learning_example_stands(id)",
    )
    .bind(VARIANT)
    .fetch_one(f.handle.pool())
    .await?)
}

#[tokio::test]
async fn an_exclusion_takes_the_fit_out_also_while_fitting_is_off() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    many_receipts(&f, 60).await?;
    let fit = in_force_and_learnt_from_everything(&f).await?;
    assert_eq!(in_force_after(&f, false).await?, Some(fit));
    assert_eq!(cases_a_trainer_can_read(&f).await?, 60);
    sqlx::query(
        "INSERT INTO decisions.learning_reserved_groups (group_key, reason)
         SELECT 'session:' || max(session_id), 'test' FROM memory.supplied_items",
    )
    .execute(f.handle.pool())
    .await?;
    assert_eq!(in_force_after(&f, false).await?, Some(fit));
    assert_eq!(cases_a_trainer_can_read(&f).await?, 59);
    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('test', '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions (session_id, reason, import_batch_id)
         SELECT i.session_id, 'scratch_project', batch.id FROM memory.supplied_items i, batch",
    )
    .execute(f.handle.pool())
    .await?;
    assert_eq!(in_force_after(&f, false).await?, None);
    assert_eq!(
        cases_a_trainer_can_read(&f).await?,
        0,
        "a late exclusion reaches the stored rows without a fit"
    );
    let fits: i64 = sqlx::query_scalar("SELECT count(*) FROM memory.lesson_selection_fits")
        .fetch_one(f.handle.pool())
        .await?;
    assert_eq!(fits, 1, "nothing was fitted");
    f.db.cleanup().await
}

#[tokio::test]
async fn an_exclusion_after_a_fit_takes_it_out_also_when_every_case_it_lists_stands()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    many_receipts(&f, 60).await?;
    let session: i64 = sqlx::query_scalar("SELECT max(session_id) FROM memory.supplied_items")
        .fetch_one(f.handle.pool())
        .await?;
    let before = in_force_without(&f, Some(session)).await?;
    assert_eq!(in_force_after(&f, false).await?, Some(before));
    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('test', '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions (session_id, reason, import_batch_id)
         SELECT $1, 'scratch_project', batch.id FROM batch",
    )
    .bind(session)
    .execute(f.handle.pool())
    .await?;
    assert_eq!(in_force_after(&f, false).await?, None);
    let why: Option<String> =
        sqlx::query_scalar("SELECT taken_back_why FROM memory.lesson_selection_fits WHERE id = $1")
            .bind(before)
            .fetch_one(f.handle.pool())
            .await?;
    assert!(why.is_some_and(|why| why.contains("left out since")));

    let made_without_it = in_force_and_learnt_from_everything(&f).await?;
    assert_eq!(in_force_after(&f, false).await?, Some(made_without_it));

    assert_eq!(cases_a_trainer_can_read(&f).await?, 59);
    assert_eq!(cases_that_stand(&f).await?, 59);
    sqlx::query("UPDATE memory.lessons SET text = 'Run `scripts/cx` for every test'")
        .execute(f.handle.pool())
        .await?;
    assert_eq!(cases_that_stand(&f).await?, 0, "before the next pass");
    assert_eq!(in_force_after(&f, false).await?, Some(made_without_it));
    assert_eq!(cases_a_trainer_can_read(&f).await?, 0);
    f.db.cleanup().await
}
