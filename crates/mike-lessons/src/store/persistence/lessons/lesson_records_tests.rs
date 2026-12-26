use super::LessonOutcome;
use crate::analysis::embeddings::{EmbeddingConfig, EmbeddingService};
use crate::lesson_cache::{Ask, LessonRelevance, LessonSnapshot, SessionAudience};
use crate::lesson_worker::LessonCache;
use crate::lesson_worker::refresh::refresh_lesson_cache_inner;
use crate::lesson_worker::relevance::refresh;
use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

async fn record(f: &SituationFixture, lesson: i64) -> anyhow::Result<Option<(i64, i64, i64)>> {
    let found = f.handle.lessons().lesson_records(&[lesson]).await?;
    Ok(found
        .iter()
        .find(|row: &&LessonOutcome| row.lesson_id == lesson)
        .map(|row| (row.judged_all, row.judged, row.used)))
}

#[tokio::test]
async fn lesson_record_counts_receipts_and_no_verdict_of_a_model() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Read the log before restarting").await?;
    let model_only = f.lesson("Quote the path in every command").await?;
    f.judged(model_only, 0, "used", None).await?;
    f.judged(lesson, 0, "used", None).await?;
    f.judged(model_only, 1, "not_applicable", Some("used"))
        .await?;
    sqlx::query(
        "UPDATE memory.supplied_item_verdicts v SET model = 'local/qwen3-4b-decisions-2'
           FROM memory.supplied_items i
          WHERE i.id = v.supplied_item_id AND i.lesson_id = $1",
    )
    .bind(model_only)
    .execute(f.handle.pool())
    .await?;
    f.received(lesson, 1, "not_applicable").await?;
    f.rebuilt().await?;
    assert_eq!(record(&f, lesson).await?, Some((1, 0, 0)));
    let unknown = f
        .lesson("It applied, and nobody saw what came of it")
        .await?;
    f.received(unknown, 1, "applied").await?;
    f.rebuilt().await?;
    let found = f.handle.lessons().lesson_records(&[unknown]).await?;
    assert_eq!(
        (found[0].judged, found[0].used, found[0].ignored),
        (1, 0, 0)
    );
    assert_eq!(record(&f, model_only).await?, None);
    let outcome = f.handle.lessons().lesson_outcome(model_only).await?;
    assert_eq!(
        (outcome.judged_all, outcome.used, outcome.ignored),
        (0, 0, 0)
    );
    f.db.cleanup().await
}

#[tokio::test]
async fn lesson_record_leaves_out_what_the_rules_file_gave() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Name the port in the log line").await?;
    f.received_on(lesson, 0, "used", "standing").await?;
    f.rebuilt().await?;
    assert_eq!(record(&f, lesson).await?, None);
    f.received(lesson, 1, "ignored").await?;
    f.rebuilt().await?;
    assert_eq!(record(&f, lesson).await?, Some((1, 1, 0)));
    f.db.cleanup().await
}

#[tokio::test]
async fn a_verdict_set_by_hand_takes_a_receipt_it_denies_out_and_teaches_nothing()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let denied = f.lesson("Not used, says the receipt").await?;
    let beside = f.lesson("Used, says the receipt").await?;
    let agreed = f.lesson("Used, say both").await?;
    let unsettled = f.lesson("Only set by hand").await?;
    let item = f.received(denied, 0, "ignored").await?;
    f.checked_by_hand(item, "used").await?;
    let item = f.received(beside, 0, "used").await?;
    f.checked_by_hand(item, "not_applicable").await?;
    let item = f.received(agreed, 0, "used").await?;
    f.checked_by_hand(item, "used").await?;
    f.judged(unsettled, 0, "ignored", Some("used")).await?;
    let evidence = f.rebuilt().await?;
    for lesson in [denied, beside, unsettled] {
        assert_eq!(record(&f, lesson).await?, None);
    }
    assert_eq!(record(&f, agreed).await?, Some((1, 1, 1)));
    let taught: Vec<i64> =
        crate::lesson_use::examples::examples(&evidence, f.database_now().await?)
            .iter()
            .map(|row| row.lesson_id)
            .collect();
    assert_eq!(taught, [agreed]);
    f.db.cleanup().await
}

#[tokio::test]
async fn outcome_counts_return_not_applicable_and_judged_all() -> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let mixed = f.lesson("used once and beside the point once").await?;
    let beside = f.lesson("beside the point").await?;
    let by_model = f.lesson("judged by a model and by hand only").await?;
    f.received(mixed, 0, "not_applicable").await?;
    f.received(mixed, 1, "used").await?;
    f.received(beside, 0, "not_applicable").await?;
    f.judged(by_model, 0, "used", Some("used")).await?;
    let mut found = f
        .handle
        .lessons()
        .lesson_outcomes(&[mixed, beside, by_model])
        .await?;
    found.sort_by_key(|outcome| outcome.lesson_id);
    let counts: Vec<_> = found
        .iter()
        .map(|o| {
            (
                o.lesson_id,
                o.judged,
                o.used,
                o.ignored,
                o.not_applicable,
                o.judged_all,
            )
        })
        .collect();
    assert_eq!(counts, [(mixed, 1, 1, 0, 0, 1), (beside, 0, 0, 0, 1, 1)]);
    Ok(())
}

fn match_score(relevance: &LessonRelevance, lessons: &LessonSnapshot, project: i64) -> Option<f32> {
    let candidates: Vec<_> = lessons.for_project(Some(project)).iter().collect();
    let session = uuid::Uuid::new_v4().to_string();
    let ask = Ask {
        session: &session,
        query: "rebuild the index after a restore",
        limit: 1,
        audience: SessionAudience::Operator,
        topic_only: None,
        program: false,
    };
    relevance.select_counted(&candidates, ask).best_score
}

#[tokio::test]
async fn lesson_selection_ranks_a_reworded_lesson_by_the_old_texts_record() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let old = f.lesson("Rebuild the index").await?;
    f.received(old, 1, "ignored").await?;
    let new = f
        .rewritten(old, "After a restore, rebuild the index", "project_review")
        .await?;
    f.rebuilt().await?;
    assert_eq!(record(&f, new).await?, Some((1, 1, 0)));
    let cache = LessonCache::default();
    refresh_lesson_cache_inner(&f.handle, &cache).await;
    let lessons = cache.load_full();
    let relevance = LessonRelevance::default();
    let before = match_score(&relevance, &lessons, f.project);
    let embedder = EmbeddingService::new(&EmbeddingConfig::default());
    refresh(&relevance, &embedder, &f.handle, &lessons).await;
    let after = match_score(&relevance, &lessons, f.project);
    assert!(before.is_some() && after < before, "{before:?} {after:?}");
    f.db.cleanup().await
}
