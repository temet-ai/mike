use std::collections::BTreeSet;

use super::FitRow;
use super::selection_tests::row;
use crate::analysis::embeddings::{EmbeddingConfig, EmbeddingService};
use crate::lesson_cache::{Ask, LessonRelevance, LessonSnapshot, SessionAudience};
use crate::lesson_use::evidence::Evidence;
use crate::lesson_worker::relevance::{check_history, refresh};
use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

async fn exclude(f: &SituationFixture, turn: Option<usize>) -> anyhow::Result<()> {
    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES (gen_random_uuid()::text, '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions
                (session_id, operator_turn_id, reason, import_batch_id)
         SELECT s.id, (SELECT t.id FROM memory.operator_turns t WHERE t.start_request_id = $2),
                'probe_prompt', batch.id
           FROM batch, sessions.sessions s
          WHERE s.session_uuid = $1",
    )
    .bind(f.session)
    .bind(turn.map(|turn| f.requests[turn]))
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn counted_and_mark(f: &SituationFixture) -> anyhow::Result<(BTreeSet<i64>, String)> {
    let supplies = f.rebuilt().await?.supplies;
    let mark = f.handle.lessons().selection_evidence_mark().await?;
    Ok((supplies.iter().map(|supply| supply.item_id).collect(), mark))
}

#[tokio::test]
async fn an_excluded_turn_or_session_is_left_out_until_the_exclusion_is_withdrawn()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Run `scripts/cx` for every build").await?;
    let first = f.received(lesson, 3, "used").await?;
    let second = f.received(lesson, 4, "used").await?;
    let (all, untouched) = counted_and_mark(&f).await?;
    assert_eq!(all, BTreeSet::from([first, second]));

    exclude(&f, Some(4)).await?;
    let (without_the_turn, one_turn_out) = counted_and_mark(&f).await?;
    assert_eq!(without_the_turn, BTreeSet::from([first]));

    exclude(&f, None).await?;
    let (without_the_session, session_out) = counted_and_mark(&f).await?;
    assert!(without_the_session.is_empty());

    withdraw_exclusions(&f).await?;
    let (again, withdrawn) = counted_and_mark(&f).await?;
    assert_eq!(again, all);
    let marks = BTreeSet::from([untouched, one_turn_out, session_out, withdrawn]);
    assert_eq!(
        marks.len(),
        4,
        "each change has the running fits checked again"
    );
    f.db.cleanup().await
}

async fn turn_of(f: &SituationFixture, turn: usize) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT id FROM memory.operator_turns WHERE start_request_id = $1")
            .bind(f.requests[turn])
            .fetch_one(f.handle.pool())
            .await?,
    )
}

async fn withdraw_exclusions(f: &SituationFixture) -> anyhow::Result<()> {
    sqlx::query("UPDATE eval.population_exclusions SET withdrawn_at = now()")
        .execute(f.handle.pool())
        .await?;
    Ok(())
}

#[tokio::test]
async fn a_case_goes_out_with_any_turn_that_its_session_had_seen() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Run `scripts/cx` for every build").await?;
    let early = f.received(lesson, 1, "used").await?;
    let late = f.received(lesson, 3, "used").await?;
    let both = BTreeSet::from([early, late]);
    let between = turn_of(&f, 2).await?;
    let named = |evidence: &Evidence| {
        let supplies = evidence.supplies.iter();
        let with = supplies.filter(|supply| supply.turns.contains(&between));
        with.map(|supply| supply.item_id).collect::<Vec<_>>()
    };
    let before = f.rebuilt().await?;
    assert_eq!(
        named(&before),
        [late],
        "it is in the mean of the last turns"
    );
    assert!(before.left_out.is_empty());

    exclude(&f, Some(2)).await?;
    let after = f.rebuilt().await?;
    assert_eq!(named(&after), Vec::<i64>::new());
    assert_eq!(counted_and_mark(&f).await?.0, BTreeSet::from([early]));
    assert_eq!(after.left_out.len(), 1, "what others kept of it is known");

    withdraw_exclusions(&f).await?;
    exclude(&f, Some(4)).await?;
    assert_eq!(counted_and_mark(&f).await?.0, both, "it came after both");
    sqlx::query(
        "UPDATE memory.operator_turns SET created_at = now() - interval '90 minutes' WHERE id = $1",
    )
    .bind(turn_of(&f, 4).await?)
    .execute(f.handle.pool())
    .await?;
    assert!(
        counted_and_mark(&f).await?.0.is_empty(),
        "it came before the receipts settled"
    );
    f.db.cleanup().await
}

async fn counts_when_parent_via(
    f: &SituationFixture,
    item: i64,
    via: &str,
) -> anyhow::Result<bool> {
    sqlx::query("UPDATE sessions.sessions SET parent_via = $2 WHERE session_uuid = $1")
        .bind(f.session)
        .bind(via)
        .execute(f.handle.pool())
        .await?;
    Ok(counted_and_mark(f).await?.0.contains(&item))
}

async fn counted_as_reworded(
    f: &SituationFixture,
    lesson: i64,
    text: &str,
) -> anyhow::Result<(BTreeSet<i64>, String)> {
    sqlx::query("UPDATE memory.lessons SET text = $2 WHERE id = $1")
        .bind(lesson)
        .bind(text)
        .execute(f.handle.pool())
        .await?;
    counted_and_mark(f).await
}

#[tokio::test]
async fn a_case_goes_out_with_a_session_that_its_own_one_continues() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Run `scripts/cx` for every build").await?;
    let item = f.received(lesson, 3, "used").await?;
    sqlx::query(
        "WITH origin AS (
             INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
             VALUES (gen_random_uuid(), $2, now(), now()) RETURNING id),
         batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('origin', '{}', '{}', 'test') RETURNING id),
         left_out AS (
             INSERT INTO eval.population_exclusions (session_id, reason, import_batch_id)
             SELECT origin.id, 'scratch_project', batch.id FROM origin, batch)
         UPDATE sessions.sessions s SET parent_session_id = origin.id
           FROM origin WHERE s.session_uuid = $1",
    )
    .bind(f.session)
    .bind(f.project)
    .execute(f.handle.pool())
    .await?;
    assert!(!counts_when_parent_via(&f, item, "fork").await?);
    assert!(!counts_when_parent_via(&f, item, "resume").await?);
    assert!(counts_when_parent_via(&f, item, "clear").await?);
    f.db.cleanup().await
}

#[tokio::test]
async fn a_reworded_lesson_takes_the_cases_of_its_old_words_out() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Run `scripts/cx` for every build").await?;
    let item = f.received(lesson, 3, "used").await?;
    let (_, untouched) = counted_and_mark(&f).await?;
    let (respaced, after_blanks) =
        counted_as_reworded(&f, lesson, "Run `scripts/cx`  for every build ").await?;
    assert!(respaced.contains(&item), "blanks are no other words");
    let (reworded, after_words) =
        counted_as_reworded(&f, lesson, "Run `scripts/cx` for every test").await?;
    assert!(reworded.is_empty());
    let marks = BTreeSet::from([untouched, after_blanks, after_words]);
    assert_eq!(marks.len(), 3, "the next pass looks again after each");
    let left_out: Vec<i64> = f
        .rebuilt()
        .await?
        .left_out
        .iter()
        .map(|case| case.lesson_id)
        .collect();
    assert_eq!(left_out, [lesson]);
    f.db.cleanup().await
}

async fn row_made_from(f: &SituationFixture, evidence: &Evidence) -> anyhow::Result<FitRow> {
    let mut fit = row("candidate", None)?;
    fit.known_at = f.database_now().await?;
    fit.exclusions_known = evidence.basis.exclusions.clone();
    Ok(fit)
}

async fn fit_made_from(f: &SituationFixture, evidence: &Evidence) -> anyhow::Result<i64> {
    f.put_in_force(&row_made_from(f, evidence).await?).await
}

async fn loaded(f: &SituationFixture) -> anyhow::Result<Option<i64>> {
    let fit = f.handle.lessons().selection_in_force().await?;
    Ok(fit.map(|fit| fit.fit_id))
}

async fn why_taken_back(f: &SituationFixture, fit: i64) -> anyhow::Result<Option<String>> {
    let fits = f.handle.lessons().selection_fits(10).await?;
    let found = fits.into_iter().find(|kept| kept.id == fit);
    Ok(found.and_then(|kept| kept.taken_back_why))
}

async fn another_session(f: &SituationFixture) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES (gen_random_uuid(), $1, now(), now()) RETURNING id",
    )
    .bind(f.project)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn exclude_session(f: &SituationFixture, session: i64) -> anyhow::Result<()> {
    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES (gen_random_uuid()::text, '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions (session_id, reason, import_batch_id)
         SELECT $1, 'scratch_project', batch.id FROM batch",
    )
    .bind(session)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn a_fit_is_not_loaded_while_an_exclusion_it_did_not_know_reaches_it() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Run `scripts/cx` for every build").await?;
    f.received(lesson, 3, "used").await?;
    let fit = fit_made_from(&f, &f.rebuilt().await?).await?;
    let elsewhere = another_session(&f).await?;
    exclude_session(&f, elsewhere).await?;
    assert_eq!(loaded(&f).await?, Some(fit), "it learnt nothing there");

    exclude(&f, None).await?;
    assert_eq!(loaded(&f).await?, None, "before any pass took it back");
    assert_eq!(why_taken_back(&f, fit).await?, None);

    withdraw_exclusions(&f).await?;
    assert_eq!(loaded(&f).await?, Some(fit));
    f.db.cleanup().await
}

#[tokio::test]
async fn a_fit_whose_evidence_was_read_before_an_exclusion_never_comes_in_force()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Run `scripts/cx` for every build").await?;
    f.received(lesson, 3, "used").await?;
    let read_before = f.rebuilt().await?;
    exclude(&f, None).await?;
    let late = row_made_from(&f, &read_before).await?;
    let late = f.handle.lessons().store_selection_fit(&late).await?;
    assert_eq!(f.handle.lessons().selection_on_trial().await?, None);
    let trial = ("a test", &serde_json::json!({}));
    let came_in_force = f.handle.lessons().put_in_force(late, trial).await?;
    assert!(!came_in_force, "not even when its trial held");
    assert_eq!(loaded(&f).await?, None);
    let why = why_taken_back(&f, late).await?;
    assert!(why.is_some_and(|why| why.contains("left out since")));

    let read_after = f.rebuilt().await?;
    assert!(read_after.supplies.is_empty());
    let clean = fit_made_from(&f, &read_after).await?;
    assert_eq!(loaded(&f).await?, Some(clean));
    f.db.cleanup().await
}

#[tokio::test]
async fn a_candidate_that_an_exclusion_reaches_during_its_trial_never_comes_in_force()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Run `scripts/cx` for every build").await?;
    f.received(lesson, 3, "used").await?;
    let lessons = || f.handle.lessons();
    let candidate = row_made_from(&f, &f.rebuilt().await?).await?;
    let candidate = lessons().store_selection_fit(&candidate).await?;
    let tried = lessons().selection_on_trial().await?;
    assert_eq!(tried.map(|tried| tried.fit_id), Some(candidate));

    exclude(&f, None).await?;
    assert_eq!(lessons().selection_on_trial().await?, None);
    let trial = ("a test", &serde_json::json!({}));
    assert!(!lessons().put_in_force(candidate, trial).await?);
    assert_eq!(loaded(&f).await?, None);
    let why = why_taken_back(&f, candidate).await?;
    assert!(why.is_some_and(|why| why.contains("left out since")));
    f.db.cleanup().await
}

#[tokio::test]
async fn an_exclusion_of_where_a_lesson_came_from_takes_its_cases_and_fits_out()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Run `scripts/cx` for every build").await?;
    let source = another_session(&f).await?;
    sqlx::query("UPDATE memory.lessons SET session_id = $2 WHERE id = $1")
        .bind(lesson)
        .bind(source)
        .execute(f.handle.pool())
        .await?;
    f.received(lesson, 3, "used").await?;
    let evidence = f.rebuilt().await?;
    assert_eq!(evidence.supplies.len(), 1);
    let fit = fit_made_from(&f, &evidence).await?;
    assert_eq!(loaded(&f).await?, Some(fit));

    exclude_session(&f, source).await?;
    assert_eq!(loaded(&f).await?, None);
    let after = f.rebuilt().await?;
    assert!(after.supplies.is_empty());
    assert_eq!(after.left_out.len(), 1);
    let reached = f.handle.lessons().fits_that_cannot_run().await?;
    assert_eq!(
        reached.iter().map(|one| one.fit_id).collect::<Vec<_>>(),
        [fit]
    );
    f.db.cleanup().await
}

async fn counted_judgements(
    f: &SituationFixture,
    relevance: &LessonRelevance,
    lesson: i64,
) -> anyhow::Result<i64> {
    let mut snapshot = LessonSnapshot::from_pairs([(
        f.project,
        vec![(
            "correction".to_owned(),
            "Run `scripts/cx` for every build".to_owned(),
        )],
    )]);
    for one in snapshot.by_project.values_mut().flatten() {
        one.id = lesson;
    }
    let embedder = EmbeddingService::new(&EmbeddingConfig::default());
    refresh(relevance, &embedder, &f.handle, &snapshot).await;
    let candidates: Vec<_> = snapshot.for_project(Some(f.project)).iter().collect();
    let ask = Ask {
        session: "counted-judgements",
        query: "run scripts/cx for every build",
        limit: 5,
        audience: SessionAudience::Operator,
        topic_only: None,
        program: false,
    };
    let found = relevance.select_counted(&candidates, ask);
    let inputs = found
        .considered
        .first()
        .and_then(|one| one.placed.choice.inputs);
    inputs
        .map(|inputs| inputs.record.judged)
        .ok_or_else(|| anyhow::anyhow!("the lesson was not considered"))
}

#[tokio::test]
async fn counts_and_situations_are_not_used_while_an_exclusion_they_did_not_know_reaches_them()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Run `scripts/cx` for every build").await?;
    f.received(lesson, 3, "used").await?;
    let lessons = || f.handle.lessons();
    assert!(!lessons().lesson_history_stands().await?, "nothing yet");
    f.rebuilt().await?;
    assert_eq!(lessons().lesson_records(&[lesson]).await?.len(), 1);
    assert_eq!(lessons().lesson_situations(&f.model).await?.len(), 1);
    let relevance = LessonRelevance::default();
    assert_eq!(counted_judgements(&f, &relevance, lesson).await?, 1);

    exclude(&f, None).await?;
    assert!(lessons().lesson_records(&[lesson]).await?.is_empty());
    assert!(lessons().lesson_situations(&f.model).await?.is_empty());
    check_history(&relevance, &f.handle).await;
    assert_eq!(counted_judgements(&f, &relevance, lesson).await?, 0);

    f.rebuilt().await?;
    assert!(lessons().lesson_history_stands().await?);
    assert!(lessons().lesson_records(&[lesson]).await?.is_empty());
    f.db.cleanup().await
}

#[tokio::test]
async fn counts_that_cannot_be_checked_are_dropped_and_those_of_a_reworded_lesson_are_not_read()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let reworded = f.lesson("Run `scripts/cx` for every build").await?;
    let same = f.lesson("Run `scripts/lint` before a commit").await?;
    f.received(reworded, 2, "used").await?;
    f.received(same, 3, "used").await?;
    f.rebuilt().await?;
    let relevance = LessonRelevance::default();
    assert_eq!(counted_judgements(&f, &relevance, same).await?, 1);

    sqlx::query("UPDATE memory.lessons SET text = text || ' and test' WHERE id = $1")
        .bind(reworded)
        .execute(f.handle.pool())
        .await?;
    let read = f.handle.lessons().lesson_records(&[reworded, same]).await?;
    let lessons: Vec<i64> = read.iter().map(|row| row.lesson_id).collect();
    assert_eq!(lessons, [same]);

    sqlx::query("ALTER TABLE memory.lesson_receipt_basis RENAME COLUMN known_at TO out_of_reach")
        .execute(f.handle.pool())
        .await?;
    check_history(&relevance, &f.handle).await;
    assert_eq!(counted_judgements(&f, &relevance, same).await?, 0);
    f.db.cleanup().await
}

#[tokio::test]
async fn a_worked_example_teaches_no_fit_and_keeps_its_receipt() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let rule = f.lesson("Run `scripts/cx` for every build").await?;
    let example = f.lesson("Run `fuser build.lock` on a lock").await?;
    let of_the_rule = f.received(rule, 3, "used").await?;
    let of_the_example = f.received(example, 4, "used").await?;
    let (both, _) = counted_and_mark(&f).await?;
    assert_eq!(both, BTreeSet::from([of_the_rule, of_the_example]));

    sqlx::query("UPDATE memory.lessons SET topic = 'technique:stale-lock' WHERE id = $1")
        .bind(example)
        .execute(f.handle.pool())
        .await?;
    let (counted, _) = counted_and_mark(&f).await?;
    assert_eq!(counted, BTreeSet::from([of_the_rule]));
    let records = f.handle.lessons().lesson_records(&[rule, example]).await?;
    assert_eq!(records.len(), 1, "it has no record for the ranking either");
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM decisions.lesson_receipts WHERE supplied_item_id = $1",
    )
    .bind(of_the_example)
    .fetch_one(f.handle.pool())
    .await?;
    assert_eq!(receipts, 1);
    f.db.cleanup().await
}
