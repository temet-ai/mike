use super::*;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons::NewLessonWrite;
use crate::store::persistence::lessons::placement::PlacementWrite;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::test_support::{TestDb, TestDbHandle, seed_project};

struct Fixture {
    db: TestDbHandle,
    handle: PersistHandle,
    project: i64,
}

impl Fixture {
    async fn new() -> anyhow::Result<Option<Self>> {
        let Some(server) = TestDb::bootstrap().await? else {
            return Ok(None);
        };
        let db = server.acquire().await?;
        let handle = db.persist().await?;
        let path = format!("/topic-merges/{}", Uuid::new_v4());
        let project = seed_project(handle.pool(), &path).await?;
        Ok(Some(Self {
            db,
            handle,
            project,
        }))
    }

    async fn lesson(&self, topic: &str, home: &str) -> anyhow::Result<i64> {
        let row = self
            .handle
            .lessons()
            .create_lesson_with_topic(NewLessonWrite {
                project_id: self.project,
                kind: "convention",
                text: &format!("Rule {} of {topic}.", Uuid::new_v4()),
                topic: Some(topic),
                source_turn_id: None,
                agent_id: None,
                session_db_id: None,
                request_id: None,
            })
            .await?;
        let write = PlacementWrite {
            home,
            covered_by: None,
            reason: "test",
        };
        self.handle
            .lessons()
            .set_lesson_placement(row.id, write)
            .await?;
        Ok(row.id)
    }

    async fn topic(&self, id: i64) -> anyhow::Result<Option<String>> {
        Ok(
            sqlx::query_scalar("SELECT topic FROM memory.lessons WHERE id = $1")
                .bind(id)
                .fetch_one(self.handle.pool())
                .await?,
        )
    }

    async fn apply(&self, sure: bool) -> anyhow::Result<Applied> {
        let merge = PlannedMerge {
            from: "deploy-steps".to_owned(),
            to: "deploys".to_owned(),
            found_by: "shared_words",
            probability: Some(if sure { 0.95 } else { 0.8 }),
            attempt_id: None,
            sure,
        };
        Ok(self
            .handle
            .lessons()
            .apply_topic_merges(self.project, &[merge])
            .await?)
    }

    async fn only_merge(&self) -> anyhow::Result<TopicMergeRow> {
        Ok(self.only_listed().await?.merge)
    }

    async fn only_listed(&self) -> anyhow::Result<ListedMerge> {
        let rows = self
            .handle
            .lessons()
            .topic_merges(Some(self.project), None, 10)
            .await?;
        assert_eq!(rows.len(), 1);
        rows.into_iter()
            .next()
            .ok_or_else(|| anyhow::anyhow!("no merge"))
    }
}

#[tokio::test]
async fn an_undone_merge_gives_its_lessons_back_and_never_happens_again() -> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let moved = fx.lesson("deploy-steps", "skill").await?;
    let fact = fx.lesson("deploy-steps", "memory").await?;
    let was_there = fx.lesson("deploys", "skill").await?;
    assert_eq!(
        fx.apply(true).await?,
        Applied {
            merged: 1,
            moved: 1,
            suggested: 0
        }
    );
    assert_eq!(fx.topic(moved).await?.as_deref(), Some("deploys"));
    assert_eq!(fx.topic(fact).await?.as_deref(), Some("deploy-steps"));
    let filed_later = fx.lesson("deploys", "skill").await?;

    let row = fx.only_merge().await?;
    let shown = fx.handle.lessons().lessons_of_topic_merge(row.id).await?;
    let shown: Vec<(i64, bool)> = shown.iter().map(|l| (l.id, l.moved)).collect();
    assert_eq!(
        shown,
        [(moved, true), (was_there, false), (filed_later, false)]
    );
    let undone = fx
        .handle
        .lessons()
        .decide_topic_merge(row.id, false, "operator")
        .await?
        .ok_or_else(|| anyhow::anyhow!("no such merge"))?;

    assert_eq!(
        (undone.merge.status.as_str(), undone.merge.lessons),
        (UNDONE, 1)
    );
    assert_eq!((undone.from_lessons, undone.to_lessons), (1, 2));
    assert_eq!(fx.topic(moved).await?.as_deref(), Some("deploy-steps"));
    for stays in [was_there, filed_later] {
        assert_eq!(fx.topic(stays).await?.as_deref(), Some("deploys"));
    }
    assert!(fx.apply(true).await.is_err());
    assert_eq!(fx.topic(moved).await?.as_deref(), Some("deploy-steps"));
    let apart = fx.handle.lessons().topics_kept_apart().await?;
    assert!(apart.contains(&(fx.project, "deploys".to_owned(), "deploy-steps".to_owned())));
    fx.db.cleanup().await
}

#[tokio::test]
async fn a_suggested_merge_moves_nothing_until_somebody_confirms_it() -> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let lesson = fx.lesson("deploy-steps", "skill").await?;
    assert_eq!(fx.apply(false).await?.suggested, 1);
    assert_eq!(fx.topic(lesson).await?.as_deref(), Some("deploy-steps"));
    let listed = fx.only_listed().await?;
    assert_eq!((listed.from_lessons, listed.to_lessons), (1, 0));
    assert!(listed.project_path.starts_with("/topic-merges/"));
    let row = listed.merge;
    assert_eq!((row.status.as_str(), row.lessons), (SUGGESTED, 0));

    let decided = fx
        .handle
        .lessons()
        .decide_topic_merge(row.id, true, "operator")
        .await?
        .ok_or_else(|| anyhow::anyhow!("no such merge"))?;

    let done = (decided.merge.status.as_str(), decided.merge.lessons);
    assert_eq!(done, (MERGED, 1));
    assert_eq!((decided.from_lessons, decided.to_lessons), (0, 1));
    assert_eq!(fx.topic(lesson).await?.as_deref(), Some("deploys"));
    fx.db.cleanup().await
}

#[tokio::test]
async fn every_change_of_a_lesson_keeps_the_value_it_had() -> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let lesson = fx.lesson("deploys", "skill").await?;
    sqlx::query("UPDATE memory.lessons SET text = 'Another rule.', topic = 'tests' WHERE id = $1")
        .bind(lesson)
        .execute(fx.handle.pool())
        .await?;
    sqlx::query("UPDATE memory.lessons SET consolidation_count = 4 WHERE id = $1")
        .bind(lesson)
        .execute(fx.handle.pool())
        .await?;
    let kept: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT field, old_value, cause FROM memory.lesson_changes
          WHERE lesson_id = $1 AND field IN ('text', 'topic') ORDER BY field",
    )
    .bind(lesson)
    .fetch_all(fx.handle.pool())
    .await?;
    assert_eq!(kept.len(), 2);
    assert!(kept[0].1.as_deref().is_some_and(|t| t.starts_with("Rule ")));
    assert_eq!(kept[1].1.as_deref(), Some("deploys"));
    assert!(kept.iter().all(|(_, _, cause)| cause.is_none()));
    fx.db.cleanup().await
}
