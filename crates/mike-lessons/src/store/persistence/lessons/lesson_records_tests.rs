use super::LessonOutcome;
use crate::analysis::embeddings::{EmbeddingConfig, EmbeddingService};
use crate::lesson_cache::{Ask, LessonRelevance, LessonSituation, LessonSnapshot, SessionAudience};
use crate::lesson_worker::LessonCache;
use crate::lesson_worker::refresh::refresh_lesson_cache_inner;
use crate::lesson_worker::relevance::refresh;
use crate::store::persistence::lessons::situation_test_fixture::{SituationFixture, axes};
use crate::store::persistence::lessons_repo::LessonsPersist as _;

struct Line {
    split: i64,
    old: i64,
    new: i64,
}

async fn reworded_line(f: &SituationFixture) -> anyhow::Result<Line> {
    let split = f.lesson("Rebuild the index, and tag the build").await?;
    f.judged(split, 0, "used", None).await?;
    let old = f
        .rewritten(split, "Rebuild the index", "shape_pass")
        .await?;
    let new = f
        .rewritten(old, "After a restore, rebuild the index", "project_review")
        .await?;
    Ok(Line { split, old, new })
}

async fn situation(f: &SituationFixture, lesson: i64) -> anyhow::Result<LessonSituation> {
    let lessons = f.handle.lessons();
    lessons
        .refresh_lesson_situations(&f.model, &f.embedder_key)
        .await?;
    lessons
        .lesson_situations(&f.model)
        .await?
        .into_iter()
        .find(|row| row.lesson_id == lesson)
        .ok_or_else(|| anyhow::anyhow!("no situation for lesson {lesson}"))
}

async fn record(f: &SituationFixture, lesson: i64) -> anyhow::Result<Option<(i64, i64, i64)>> {
    let found = f.handle.lessons().lesson_records(&[lesson]).await?;
    Ok(found
        .iter()
        .find(|row: &&LessonOutcome| row.lesson_id == lesson)
        .map(|row| (row.judged, row.used, row.ignored)))
}

#[tokio::test]
async fn reworded_lesson_starts_from_the_old_texts_situations() -> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let line = reworded_line(&f).await?;
    f.judged(line.old, 1, "used", None).await?;
    f.judged(line.old, 2, "not_applicable", None).await?;
    f.judged_in_rules_file(line.old, 3, "used").await?;
    let first = situation(&f, line.new).await?;
    assert_eq!((first.used_n, first.not_used_n), (1, 1));
    assert_eq!(first.used_mean, Some(axes(&[(0, 0.5), (1, 0.5)])));

    f.judged_in_rules_file(line.new, 4, "used").await?;
    f.judged(line.new, 4, "ignored", None).await?;
    let later = situation(&f, line.new).await?;
    assert_eq!((later.used_n, later.not_used_n), (1, 2));
    assert_eq!(later.used_mean, first.used_mean);
    Ok(())
}

#[tokio::test]
async fn lesson_taken_out_of_the_rules_file_drops_the_situations_it_had_there() -> anyhow::Result<()>
{
    let f = SituationFixture::shared().await?;
    let lesson = f.lesson("Name the port in the log line").await?;
    f.judged_in_rules_file(lesson, 1, "used").await?;
    assert_eq!(situation(&f, lesson).await?.used_n, 1);

    f.taken_out_of_rules_file(lesson).await?;
    sqlx::query(
        "UPDATE memory.lesson_situations SET refreshed_at = now() - interval '2 days'
          WHERE lesson_id = $1",
    )
    .bind(lesson)
    .execute(f.handle.pool())
    .await?;
    let found = situation(&f, lesson).await?;
    assert_eq!((found.used_n, found.used_mean.is_none()), (0, true));
    Ok(())
}

#[tokio::test]
async fn reworded_lesson_starts_from_the_old_texts_record() -> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let line = reworded_line(&f).await?;
    f.judged(line.old, 1, "ignored", None).await?;
    f.judged_in_rules_file(line.old, 2, "used").await?;
    assert_eq!(record(&f, line.new).await?, Some((1, 0, 1)));
    f.judged_in_rules_file(line.new, 3, "used").await?;
    assert_eq!(record(&f, line.new).await?, Some((1, 0, 1)));

    let ids = [line.split, line.old, line.new];
    let mut judged: Vec<_> = f
        .handle
        .lessons()
        .judged_lesson_supplies()
        .await?
        .into_iter()
        .filter(|supply| ids.contains(&supply.lesson_id))
        .map(|supply| (supply.lesson_id, supply.verdict))
        .collect();
    judged.sort_unstable();
    let expected = [(line.split, "used"), (line.new, "ignored")];
    assert_eq!(judged, expected.map(|(id, verdict)| (id, verdict.into())));
    Ok(())
}

#[tokio::test]
async fn lesson_record_leaves_out_the_rules_file_only_for_a_prompt_only_lesson()
-> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let line = reworded_line(&f).await?;
    let plain = f.lesson("Read the log before restarting").await?;
    let taken_out = f.lesson("Quote the path in every command").await?;
    f.taken_out_of_rules_file(taken_out).await?;
    for lesson in [plain, taken_out, line.old] {
        f.judged(lesson, 1, "ignored", None).await?;
        f.judged_in_rules_file(lesson, 2, "used").await?;
    }
    assert_eq!(record(&f, plain).await?, Some((1, 1, 0)));
    assert_eq!(record(&f, line.old).await?, Some((1, 1, 0)));
    assert_eq!(record(&f, taken_out).await?, Some((1, 0, 1)));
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
    };
    relevance.select_counted(&candidates, ask).best_score
}

#[tokio::test]
async fn lesson_selection_ranks_a_reworded_lesson_by_the_old_texts_record() -> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let line = reworded_line(&f).await?;
    f.judged(line.old, 1, "ignored", None).await?;
    let cache = LessonCache::default();
    refresh_lesson_cache_inner(&f.handle, &cache).await;
    let lessons = cache.load_full();
    let relevance = LessonRelevance::default();
    let before = match_score(&relevance, &lessons, f.project);
    let embedder = EmbeddingService::new(&EmbeddingConfig::default());
    refresh(&relevance, &embedder, &f.handle, &lessons).await;
    let after = match_score(&relevance, &lessons, f.project);
    assert!(before.is_some() && after < before, "{before:?} {after:?}");
    Ok(())
}

#[tokio::test]
async fn verdicts_by_our_own_model_count_nowhere() -> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let lesson = f.lesson("Close the pager before the shell").await?;
    f.judged(lesson, 1, "ignored", None).await?;
    f.judged(lesson, 2, "not_applicable", Some("used")).await?;
    let before = situation(&f, lesson).await?;
    assert_eq!((before.used_n, before.not_used_n), (1, 1));
    sqlx::query(
        "UPDATE memory.supplied_item_verdicts v SET model = 'local/qwen3-4b-decisions-2'
           FROM memory.supplied_items i
          WHERE i.id = v.supplied_item_id AND i.lesson_id = $1",
    )
    .bind(lesson)
    .execute(f.handle.pool())
    .await?;
    sqlx::query(
        "UPDATE memory.lesson_situations SET refreshed_at = now() - interval '2 days'
          WHERE lesson_id = $1",
    )
    .bind(lesson)
    .execute(f.handle.pool())
    .await?;

    let after = situation(&f, lesson).await?;
    assert_eq!((after.used_n, after.not_used_n), (1, 0));
    assert_eq!(record(&f, lesson).await?, Some((1, 1, 0)));
    let outcome = f.handle.lessons().lesson_outcome(lesson).await?;
    assert_eq!((outcome.used, outcome.ignored), (1, 0));
    let supplies = f.handle.lessons().judged_lesson_supplies().await?;
    let verdicts: Vec<_> = supplies
        .iter()
        .filter(|supply| supply.lesson_id == lesson)
        .map(|supply| supply.verdict.as_str())
        .collect();
    assert_eq!(verdicts, ["used"], "only the one checked by hand");
    Ok(())
}
