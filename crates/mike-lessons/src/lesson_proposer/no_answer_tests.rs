use serde_json::Value;

use super::decider_stub::{
    Bench, LEFT_OUT, StubDecider, let_the_wait_after_unusable_answers_pass, noul, pick, refusal,
};
use super::{audience_pass, purpose, purpose_pick, run_tick, shape_pass};
use crate::store::persistence::lessons::NewLessonWrite;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistHandle, test_support};

const STATUS_WORDED_RULE: &str = "Done means the tests pass on the pushed commit.";
const PLAIN_RULE: &str = "Run cargo fmt before pushing.";

pub(super) struct Fixture {
    pub(super) db: test_support::TestDbHandle,
    pub(super) handle: PersistHandle,
    project_id: i64,
}

impl Fixture {
    pub(super) async fn new() -> anyhow::Result<Option<Self>> {
        let Some(db) = test_support::acquire_ephemeral_db().await? else {
            return Ok(None);
        };
        let handle = db.persist().await?;
        let project_id = test_support::seed_project(handle.pool(), "/tmp/no-answer").await?;
        Ok(Some(Self {
            db,
            handle,
            project_id,
        }))
    }

    pub(super) async fn lesson(&self, text: &str) -> anyhow::Result<i64> {
        let row = self
            .handle
            .lessons()
            .create_lesson_with_topic(NewLessonWrite {
                project_id: self.project_id,
                kind: "convention",
                text,
                topic: None,
                source_turn_id: None,
                agent_id: None,
                session_db_id: None,
                request_id: None,
            })
            .await?;
        Ok(row.id)
    }

    async fn skill_lesson(&self, project_id: i64, topic: &str, text: &str) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id, topic, placement_id, placed_at)
             SELECT $1, k.id, $3, s.id, $2, p.id, now()
               FROM memory.lesson_kinds k, memory.lesson_stages s, memory.lesson_placements p
              WHERE k.code = 'convention' AND s.code = 'daily' AND p.code = 'skill'
             RETURNING id",
        )
        .bind(project_id)
        .bind(topic)
        .bind(text)
        .fetch_one(self.handle.pool())
        .await?)
    }

    async fn topic(&self, id: i64) -> anyhow::Result<Option<String>> {
        Ok(
            sqlx::query_scalar("SELECT topic FROM memory.lessons WHERE id = $1")
                .bind(id)
                .fetch_one(self.handle.pool())
                .await?,
        )
    }

    pub(super) async fn audience(&self, id: i64) -> anyhow::Result<Option<String>> {
        Ok(
            sqlx::query_scalar("SELECT audience FROM memory.lessons WHERE id = $1")
                .bind(id)
                .fetch_one(self.handle.pool())
                .await?,
        )
    }

    pub(super) async fn shape(&self, id: i64) -> anyhow::Result<Option<String>> {
        let finding = self.handle.lessons().shape_finding(id).await?;
        Ok(finding.map(|found| found.shape))
    }

    pub(super) async fn maintenance_calls(&self) -> anyhow::Result<i64> {
        let spent: Option<i64> = sqlx::query_scalar(
            "SELECT maintenance_consumed FROM memory.lesson_proposer_daily_budget
              WHERE day = (now() AT TIME ZONE 'UTC')::date",
        )
        .fetch_optional(self.handle.pool())
        .await?;
        Ok(spent.unwrap_or(0))
    }
}

#[tokio::test]
async fn lesson_shape_without_an_answer_stays_unread_until_the_next_tick_answers()
-> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let flagged = fx.lesson(STATUS_WORDED_RULE).await?;
    let plain = fx.lesson(PLAIN_RULE).await?;
    let decider = StubDecider::failing().await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    let report = shape_pass::run_pass(&bench.deps()).await;

    assert_eq!((report.checked, report.unanswered), (1, 1), "{report:?}");
    assert_eq!(fx.shape(flagged).await?, None);
    assert_eq!(fx.shape(plain).await?.as_deref(), Some("rule"));
    assert_eq!(fx.maintenance_calls().await?, 0);

    decider.now_answers(|_, _| noul(0.9)).await;
    let report = shape_pass::run_pass(&bench.deps()).await;

    assert_eq!((report.checked, report.unanswered), (1, 0), "{report:?}");
    assert_eq!(fx.shape(flagged).await?.as_deref(), Some("rule"));
    assert!(
        fx.handle
            .lessons()
            .unchecked_lessons_for_shape(10)
            .await?
            .is_empty()
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn lesson_shape_refused_for_the_first_group_still_settles_the_lessons_behind_it()
-> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let mut lessons = Vec::new();
    for n in 0..6 {
        lessons.push(
            fx.lesson(&format!("Done means check {n} has passed."))
                .await?,
        );
    }
    let behind = lessons[5];
    let decider = StubDecider::answering(move |key, _| {
        if key.ends_with(&format!("_{behind}")) {
            noul(0.9)
        } else {
            refusal()
        }
    })
    .await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    let report = shape_pass::run_pass(&bench.deps()).await;

    assert_eq!((report.checked, report.unanswered), (1, 5), "{report:?}");
    assert_eq!(fx.shape(behind).await?.as_deref(), Some("rule"));
    for open in &lessons[..5] {
        assert_eq!(fx.shape(*open).await?, None);
    }
    fx.db.cleanup().await
}

#[tokio::test]
async fn lesson_shape_switched_off_keeps_the_word_rule() -> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let flagged = fx.lesson(STATUS_WORDED_RULE).await?;
    let decider = StubDecider::failing().await;
    let mut bench = Bench::new(decider.env_in_mode(&fx.handle, "off")?)?;
    bench.settings.maintenance_max_per_day = 0;

    shape_pass::run_pass(&bench.deps()).await;

    assert_eq!(fx.shape(flagged).await?.as_deref(), Some("status"));
    assert_eq!(decider.calls().await, 0);
    fx.db.cleanup().await
}

#[tokio::test]
async fn topic_merge_without_an_answer_keeps_topics_that_share_words_apart_until_one_comes()
-> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let (kept, moved) = ("deploying-the-proxy", "proxy-deploy-steps");
    assert!(purpose::same_purpose(kept, moved));
    fx.skill_lesson(fx.project_id, kept, "Deploy through start-proxy.sh.")
        .await?;
    fx.skill_lesson(fx.project_id, kept, "Watch the proxy log after a deploy.")
        .await?;
    let lesson = fx
        .skill_lesson(fx.project_id, moved, "Pull main before the deploy.")
        .await?;
    let decider = StubDecider::failing().await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    let report = purpose::run_pass(&bench.deps()).await;

    assert_eq!(report, purpose::PurposeReport::default());
    assert_eq!(fx.topic(lesson).await?.as_deref(), Some(moved));
    assert_eq!(decider.calls().await, 1);

    decider.now_answers(|_, _| noul(0.9)).await;
    let report = purpose::run_pass(&bench.deps()).await;

    assert_eq!((report.merged_topics, report.moved_lessons), (1, 1));
    assert_eq!(fx.topic(lesson).await?.as_deref(), Some(kept));
    fx.db.cleanup().await
}

#[tokio::test]
async fn topic_merge_refused_for_one_project_still_settles_the_project_behind_it()
-> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let behind = test_support::seed_project(fx.handle.pool(), "/tmp/no-answer-behind").await?;
    let mut lessons = Vec::new();
    for project_id in [fx.project_id, behind] {
        fx.skill_lesson(project_id, "database-migration", "Number it last.")
            .await?;
        let text = format!("Project {project_id} runs them on boot.");
        lessons.push(
            fx.skill_lesson(project_id, "database-migrations", &text)
                .await?,
        );
    }
    let refused = format!("Project {} runs them on boot.", fx.project_id);
    let decider = StubDecider::answering(move |_, state| {
        if state.to_string().contains(&refused) {
            refusal()
        } else {
            noul(0.9)
        }
    })
    .await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    let report = purpose::run_pass(&bench.deps()).await;

    assert_eq!(report.merged_topics, 1, "{report:?}");
    assert_eq!(
        fx.topic(lessons[0]).await?.as_deref(),
        Some("database-migrations")
    );
    assert_eq!(
        fx.topic(lessons[1]).await?.as_deref(),
        Some("database-migration")
    );
    fx.db.cleanup().await
}

fn audience_for(answered: i64) -> impl Fn(&str, &Value) -> Value {
    move |key, _| {
        if key == audience_pass::key(answered) {
            pick("any")
        } else {
            refusal()
        }
    }
}

#[tokio::test]
async fn lesson_audience_without_an_answer_stays_open_and_costs_no_maintenance_call()
-> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let first = fx.lesson(PLAIN_RULE).await?;
    let second = fx.lesson(STATUS_WORDED_RULE).await?;
    let decider = StubDecider::failing().await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    let report = audience_pass::run_pass(&bench.deps()).await;

    assert_eq!((report.decided, report.unanswered), (0, 2), "{report:?}");
    assert_eq!(fx.audience(first).await?, None);
    assert_eq!(fx.maintenance_calls().await?, 0);

    decider.now_answers(audience_for(first)).await;
    let report = audience_pass::run_pass(&bench.deps()).await;

    assert_eq!((report.decided, report.unanswered), (1, 1), "{report:?}");
    assert_eq!(fx.audience(first).await?.as_deref(), Some("any"));
    assert_eq!(fx.audience(second).await?, None);
    assert_eq!(fx.maintenance_calls().await?, 1);

    decider.now_answers(audience_for(second)).await;
    let waits = audience_pass::run_pass(&bench.deps()).await;

    assert_eq!(waits, audience_pass::AudienceReport::default());
    assert_eq!(decider.calls().await, 0);

    let_the_wait_after_unusable_answers_pass(&fx.handle).await?;
    audience_pass::run_pass(&bench.deps()).await;

    assert_eq!(fx.audience(second).await?.as_deref(), Some("any"));
    let marked: Vec<Option<String>> =
        sqlx::query_scalar("SELECT applied FROM decisions.records WHERE point = $1 ORDER BY id")
            .bind(audience_pass::POINT)
            .fetch_all(fx.handle.pool())
            .await?;
    assert_eq!(
        marked.iter().map(Option::as_deref).collect::<Vec<_>>(),
        vec![None, Some("chosen"), Some("chosen")]
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn lesson_audience_refused_counts_against_the_daily_limit() -> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let lesson = fx.lesson(PLAIN_RULE).await?;
    let decider = StubDecider::answering(|_, _| refusal()).await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    audience_pass::run_pass(&bench.deps()).await;

    assert_eq!(fx.audience(lesson).await?, None);
    assert_eq!(fx.maintenance_calls().await?, 1);
    fx.db.cleanup().await
}

#[tokio::test]
async fn lesson_audience_left_out_of_a_joined_answer_does_not_hold_its_neighbours()
-> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let left_out = fx.lesson("Never answered.").await?;
    let neighbours = [
        fx.lesson(PLAIN_RULE).await?,
        fx.lesson("Pull first.").await?,
    ];
    let key_left_out = audience_pass::key(left_out);
    let decider = StubDecider::answering(move |key, _| {
        if key == key_left_out {
            LEFT_OUT
        } else {
            pick("any")
        }
    })
    .await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    let report = audience_pass::run_pass(&bench.deps()).await;

    assert_eq!((report.decided, report.unanswered), (2, 1), "{report:?}");
    for lesson in neighbours {
        assert_eq!(fx.audience(lesson).await?.as_deref(), Some("any"));
    }
    assert_eq!(fx.audience(left_out).await?, None);
    assert_eq!(fx.maintenance_calls().await?, 4);
    fx.db.cleanup().await
}

#[tokio::test]
async fn lesson_shape_left_out_of_a_joined_answer_does_not_hold_its_neighbours()
-> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let left_out = fx.lesson("Done means the log is empty.").await?;
    let neighbour = fx.lesson(STATUS_WORDED_RULE).await?;
    let decider = StubDecider::answering(move |key, _| {
        if key.ends_with(&format!("_{left_out}")) {
            LEFT_OUT
        } else {
            noul(0.9)
        }
    })
    .await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    let report = shape_pass::run_pass(&bench.deps()).await;

    assert_eq!((report.checked, report.unanswered), (1, 1), "{report:?}");
    assert_eq!(fx.shape(neighbour).await?.as_deref(), Some("rule"));
    assert_eq!(fx.shape(left_out).await?, None);

    let asked = decider.calls().await;
    shape_pass::run_pass(&bench.deps()).await;
    assert_eq!(decider.calls().await, asked);

    let_the_wait_after_unusable_answers_pass(&fx.handle).await?;
    decider.now_answers(|_, _| noul(0.9)).await;
    shape_pass::run_pass(&bench.deps()).await;
    assert_eq!(fx.shape(left_out).await?.as_deref(), Some("rule"));
    fx.db.cleanup().await
}

#[tokio::test]
async fn lesson_shape_stops_after_three_refused_calls_in_a_row() -> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    for n in 0..20 {
        fx.lesson(&format!("Done means check {n} has passed."))
            .await?;
    }
    let decider = StubDecider::answering(|_, _| refusal()).await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    let report = shape_pass::run_pass(&bench.deps()).await;

    assert_eq!(decider.calls().await, 3);
    assert_eq!((report.checked, report.unanswered), (0, 20), "{report:?}");
    fx.db.cleanup().await
}

async fn topics_that_share_words(fx: &Fixture, projects: usize) -> anyhow::Result<()> {
    for n in 0..projects {
        let project = format!("/tmp/no-answer-topics-{n}");
        let project_id = test_support::seed_project(fx.handle.pool(), &project).await?;
        for topic in ["database-migration", "database-migrations"] {
            let text = format!("Project {n} keeps {topic} in one folder.");
            fx.skill_lesson(project_id, topic, &text).await?;
        }
    }
    Ok(())
}

#[tokio::test]
async fn topic_merge_stops_after_three_refusals_and_goes_on_with_the_others_next_time()
-> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    topics_that_share_words(&fx, 5).await?;
    let decider = StubDecider::answering(|_, _| refusal()).await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    let report = purpose::run_pass(&bench.deps()).await;

    assert_eq!(report, purpose::PurposeReport::default());
    assert_eq!(decider.calls().await, 3);

    decider.now_answers(|_, _| noul(0.9)).await;
    let report = purpose::run_pass(&bench.deps()).await;

    assert_eq!(report.merged_topics, 2, "{report:?}");
    assert_eq!(decider.calls().await, 2);

    let_the_wait_after_unusable_answers_pass(&fx.handle).await?;
    let report = purpose::run_pass(&bench.deps()).await;

    assert_eq!(report.merged_topics, 3, "{report:?}");
    fx.db.cleanup().await
}

#[tokio::test]
async fn topic_merge_does_not_hold_the_proposers_lock_while_it_asks() -> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    topics_that_share_words(&fx, 1).await?;
    let (asked, mut was_asked) = tokio::sync::mpsc::unbounded_channel();
    let (go_on, may_go_on) = std::sync::mpsc::channel::<()>();
    let may_go_on = std::sync::Mutex::new(may_go_on);
    let decider = StubDecider::answering(move |_, _| {
        let _ = asked.send(());
        if let Ok(may_go_on) = may_go_on.lock() {
            let _ = may_go_on.recv();
        }
        noul(0.9)
    })
    .await;
    let bench = Bench::new(decider.env_of_one_point(&fx.handle, purpose_pick::POINT)?)?;

    let deps = bench.deps();
    let lock_while_asking = async {
        was_asked.recv().await;
        let lock = fx.handle.lessons().lock_lesson_proposer().await?;
        let was_free = lock.is_some();
        if let Some(lock) = lock {
            lock.rollback().await?;
        }
        go_on.send(())?;
        anyhow::Ok(was_free)
    };
    let (report, was_free) = tokio::join!(run_tick(&deps), lock_while_asking);

    assert!(was_free?);
    assert_eq!(report.purpose.merged_topics, 1, "{report:?}");
    fx.db.cleanup().await
}
