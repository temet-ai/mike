use crate::lesson_cache::assignment::SentBy;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use chrono::{Duration, Utc};

use super::tests::{Fixture, any_session};
use super::{PendingVerdict, Placement, SuppliedLesson, SuppliedTopic};

const CONTINUES: Placement = Placement {
    starts_context: false,
    continues: true,
};
const STARTS: Placement = Placement {
    starts_context: true,
    continues: false,
};
pub(super) const WHOLE: Placement = Placement {
    starts_context: false,
    continues: false,
};

pub(super) fn tether(lesson_id: i64) -> [SuppliedLesson; 1] {
    [SuppliedLesson {
        lesson_id,
        route: "tether",
        score: None,
        choice: None,
        supplies: None,
        sent_by: SentBy::NoDecision,
        as_sent: None,
    }]
}

impl Fixture {
    pub(super) async fn context(&self, cause: &str, ago: Duration) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO state.session_contexts (session_id, began_at, cause, reported_by)
             SELECT s.id, clock_timestamp() - $2::interval, $3,
                    CASE WHEN $3 = 'first' THEN 'first_sight' ELSE 'proxy' END
               FROM sessions.sessions s WHERE s.session_uuid = $1",
        )
        .bind(self.session)
        .bind(ago)
        .bind(cause)
        .execute(self.handle.pool())
        .await?;
        Ok(())
    }

    pub(super) async fn rows(&self, kind: &str) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT count(*) FROM memory.supplied_items i
               JOIN sessions.sessions s ON s.id = i.session_id
              WHERE s.session_uuid = $1 AND i.item_kind = $2",
        )
        .bind(self.session)
        .bind(kind)
        .fetch_one(self.handle.pool())
        .await?)
    }

    pub(super) async fn sent_now(&self, request: i64) -> anyhow::Result<()> {
        sqlx::query("UPDATE requests.requests SET created_at = clock_timestamp() WHERE id = $1")
            .bind(request)
            .execute(self.handle.pool())
            .await?;
        Ok(())
    }

    async fn place(&self, request: i64, lesson: i64, placement: Placement) -> anyhow::Result<u64> {
        Ok(self
            .handle
            .lessons()
            .record_supplied_lessons(request, self.session, &tether(lesson), placement)
            .await?)
    }
}

#[tokio::test]
async fn supplied_rows_one_per_context_for_client_routes() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let (lesson, r) = (f.lessons[0], &f.requests);
    f.context("first", Duration::hours(2)).await?;
    assert_eq!(f.place(r[0], lesson, WHOLE).await?, 1);
    assert_eq!(
        f.place(r[1], lesson, WHOLE).await?,
        0,
        "a whole re-send is no new placement"
    );
    f.context("compacted", Duration::zero()).await?;
    f.sent_now(r[2]).await?;
    assert_eq!(
        f.place(r[2], lesson, WHOLE).await?,
        1,
        "the new context records it again"
    );
    assert_eq!(f.place(r[1], lesson, WHOLE).await?, 0);
    assert_eq!(f.rows("lesson").await?, 2);
    Ok(())
}

#[tokio::test]
async fn continuation_body_records_every_client_item() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let (lesson, r) = (f.lessons[0], &f.requests);
    f.context("first", Duration::hours(2)).await?;
    assert_eq!(f.place(r[0], lesson, WHOLE).await?, 1);
    assert_eq!(f.place(r[1], lesson, CONTINUES).await?, 1);
    assert_eq!(f.place(r[2], lesson, CONTINUES).await?, 1);
    assert_eq!(f.rows("lesson").await?, 3);
    Ok(())
}

#[tokio::test]
async fn context_starting_request_records_client_lesson_before_context_row_commits()
-> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let (lesson, r) = (f.lessons[0], &f.requests);
    f.context("first", Duration::hours(2)).await?;
    assert_eq!(f.place(r[0], lesson, WHOLE).await?, 1);
    assert_eq!(
        f.place(r[1], lesson, STARTS).await?,
        1,
        "the request that opens a new context records its placement with no context row yet"
    );
    assert_eq!(f.place(r[2], lesson, WHOLE).await?, 0);
    assert_eq!(f.rows("lesson").await?, 2);
    Ok(())
}

#[tokio::test]
async fn supplied_write_is_idempotent_per_request() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let (lesson, r) = (f.lessons[0], &f.requests);
    assert_eq!(f.place(r[0], lesson, CONTINUES).await?, 1);
    assert_eq!(f.place(r[0], lesson, CONTINUES).await?, 0);
    let proxy = [SuppliedLesson {
        lesson_id: f.lessons[1],
        route: "proxy",
        score: None,
        choice: None,
        supplies: None,
        sent_by: SentBy::NoDecision,
        as_sent: None,
    }];
    let lessons = f.handle.lessons();
    assert_eq!(
        lessons
            .record_supplied_lessons(r[0], f.session, &proxy, WHOLE)
            .await?,
        1
    );
    assert_eq!(
        lessons
            .record_supplied_lessons(r[0], f.session, &proxy, WHOLE)
            .await?,
        0
    );
    let topic = [SuppliedTopic {
        topic: "deploy".into(),
        route: "tether",
        text: "Project memory topic relevant here: deploy.".into(),
    }];
    assert_eq!(
        lessons
            .record_supplied_topics(r[0], f.session, &topic, CONTINUES)
            .await?,
        1
    );
    assert_eq!(
        lessons
            .record_supplied_topics(r[0], f.session, &topic, CONTINUES)
            .await?,
        0
    );
    assert_eq!(f.rows("lesson").await?, 2);
    assert_eq!(f.rows("topic").await?, 1);
    Ok(())
}

#[tokio::test]
async fn outcome_counts_one_per_session_across_two_contexts() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let (lesson, r) = (f.lessons[0], &f.requests);
    f.context("first", Duration::hours(2)).await?;
    f.place(r[0], lesson, WHOLE).await?;
    f.context("compacted", Duration::zero()).await?;
    f.sent_now(r[1]).await?;
    f.place(r[1], lesson, WHOLE).await?;
    let items = f
        .handle
        .lessons()
        .supplied_items_for_session(f.session, 10, 0)
        .await?;
    assert_eq!(items.len(), 2);
    let judged = sqlx::query(
        "INSERT INTO decisions.lesson_receipts
                (supplied_item_id, revision, verdict, available_at, writer, source, source_key, exposed_at)
         SELECT i.id, 1, 'ignored', now(), 'session', 'lesson_action_v1', 'tool:' || i.id, now()
           FROM memory.supplied_items i JOIN sessions.sessions s ON s.id = i.session_id
          WHERE s.session_uuid = $1 AND i.item_kind = 'lesson'",
    )
    .bind(f.session)
    .execute(f.handle.pool())
    .await?;
    assert_eq!(judged.rows_affected(), 2);
    let outcome = f.handle.lessons().lesson_outcome(lesson).await?;
    assert_eq!((outcome.judged, outcome.ignored), (1, 1));
    let retired = f
        .handle
        .lessons()
        .retire_lessons_by_outcome(&mut *f.handle.pool().acquire().await?, 2, 0.5)
        .await?;
    assert_eq!(
        retired, 0,
        "two rows of one session are one judged session, under the minimum of two"
    );
    let retirement = f.handle.lessons().lesson_retirement(lesson).await?;
    assert_eq!(retirement.retired_at, None);
    Ok(())
}

#[tokio::test]
async fn topic_rows_join_verdict_queue_and_coverage() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let pool = f.handle.pool();
    sqlx::query(
        "INSERT INTO memory.supplied_items
             (session_id, request_id, item_kind, lesson_id, topic, route, chance, item_text, supplied_at)
         SELECT s.id, $2, k.kind, CASE WHEN k.kind = 'lesson' THEN $3 END,
                CASE WHEN k.kind = 'topic' THEN 'topic-' || g END, 'tether', 1.0, 'text',
                now() - interval '48 hours'
           FROM sessions.sessions s, generate_series(1, 25) g, (VALUES ('lesson'), ('topic')) k(kind)
          WHERE s.session_uuid = $1",
    )
    .bind(f.session)
    .bind(f.requests[0])
    .bind(f.lessons[0])
    .execute(pool)
    .await?;
    let pending = f.waiting().await?;
    assert_eq!(pending.len(), 50);
    assert_eq!(pending.iter().filter(|p| p.topic.is_some()).count(), 25);

    f.judge_all("lesson").await?;
    assert_eq!(
        coverage_findings(pool).await?,
        1,
        "no topic row has a verdict"
    );
    f.judge_all("topic").await?;
    assert_eq!(coverage_findings(pool).await?, 0);
    sqlx::query("UPDATE sessions.sessions SET kind = 'ask_kit', kind_rule = 'ask_kit_cwd'")
        .execute(pool)
        .await?;
    assert!(
        coverage_findings(pool).await.is_err(),
        "nobody judges the rows of such a session, so there is nothing to check"
    );
    Ok(())
}

async fn coverage_findings(pool: &sqlx::PgPool) -> anyhow::Result<usize> {
    use crate::steerer::structural::wiring::{SUPPLY_VERDICT_COVERAGE, run_checks};
    let pass = run_checks(pool, Utc::now()).await;
    anyhow::ensure!(pass.checked.contains(&SUPPLY_VERDICT_COVERAGE), "{pass:?}");
    Ok(pass
        .findings
        .iter()
        .filter(|finding| finding.check_kind == SUPPLY_VERDICT_COVERAGE)
        .count())
}

impl Fixture {
    async fn waiting(&self) -> anyhow::Result<Vec<PendingVerdict>> {
        let now = Utc::now();
        Ok(self
            .handle
            .lessons()
            .supplied_items_pending_verdict(
                100,
                now - Duration::days(14),
                now + Duration::hours(1),
                &any_session(),
            )
            .await?)
    }

    async fn judge_all(&self, kind: &str) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO memory.supplied_item_verdicts
                    (supplied_item_id, verdict, rationale, model, input_text)
             SELECT i.id, 'used', 'test', 'fake', 'input'
               FROM memory.supplied_items i JOIN sessions.sessions s ON s.id = i.session_id
              WHERE s.session_uuid = $1 AND i.item_kind = $2",
        )
        .bind(self.session)
        .bind(kind)
        .execute(self.handle.pool())
        .await?;
        Ok(())
    }

    async fn topic(&self, request: i64, topic: &str) -> anyhow::Result<()> {
        let row = [SuppliedTopic {
            topic: topic.to_owned(),
            route: "tether",
            text: format!("Project memory topic relevant here: {topic}."),
        }];
        self.handle
            .lessons()
            .record_supplied_topics(request, self.session, &row, CONTINUES)
            .await?;
        Ok(())
    }

    async fn recall_block(&self, request: i64, carrier: &str, topic: &str) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE requests.requests
                SET transformation_manifest = CASE WHEN $2 = 'proxy' THEN jsonb_build_object('stages',
                        jsonb_build_array(jsonb_build_object('stage', 'recall_injector',
                            'outcome', 'applied', 'resolved_parameters',
                            jsonb_build_object('topics', jsonb_build_array($3::text))))) END,
                    last_user_message = CASE WHEN $2 = 'client'
                        THEN 'go on [topic: ' || $3 || '] (convention) a rule' ELSE 'go on' END
              WHERE id = $1",
        )
        .bind(request)
        .bind(carrier)
        .bind(topic)
        .execute(self.handle.pool())
        .await?;
        sqlx::query(
            "INSERT INTO requests.injected_blocks
                    (session_uuid, request_id, root_request_id, source, content_sha256, carrier)
             VALUES ($1, $2, $2, 'proxy-recall', md5($3), $4)",
        )
        .bind(self.session)
        .bind(request)
        .bind(topic)
        .bind(carrier)
        .execute(self.handle.pool())
        .await?;
        Ok(())
    }
}

#[tokio::test]
async fn topic_row_is_delivered_only_when_its_own_topic_is_in_the_next_turn() -> anyhow::Result<()>
{
    let f = Fixture::boot().await?;
    let [first, second, last] = f.requests[..] else {
        anyhow::bail!("three turns are seeded");
    };
    for topic in ["deploy", "tests"] {
        f.topic(first, topic).await?;
        f.topic(second, topic).await?;
        f.topic(last, topic).await?;
    }
    f.recall_block(second, "proxy", "tests").await?;
    f.recall_block(last, "client", "deploy").await?;
    let turns: Vec<i64> =
        sqlx::query_scalar("SELECT operator_turn_id FROM requests.requests ORDER BY id")
            .fetch_all(f.handle.pool())
            .await?;
    let waiting = f.waiting().await?;
    let asked_in_a_machine_turn = waiting
        .iter()
        .find(|p| p.turn_id == turns[0] && p.item_text.contains("deploy"))
        .map(|p| p.item_id);
    let recalls = f
        .handle
        .lessons()
        .topic_recalls(asked_in_a_machine_turn.as_slice(), &turns[1..2])
        .await?;
    assert_eq!(
        recalls
            .into_values()
            .map(|t| (t.came, t.followed))
            .collect::<Vec<_>>(),
        [(true, true)],
        "the lessons came in the turn after the machine turn that asked"
    );
    let mut found: Vec<_> = waiting
        .into_iter()
        .filter_map(|p| {
            let turn = turns.iter().position(|id| *id == p.turn_id)?;
            p.topic.map(|t| (turn, t.topic, (t.came, t.followed)))
        })
        .collect();
    found.sort();
    let expected = [
        (0, "deploy", (false, true)),
        (0, "tests", (true, true)),
        (1, "deploy", (true, true)),
        (1, "tests", (false, true)),
        (2, "deploy", (false, false)),
        (2, "tests", (false, false)),
    ]
    .map(|(turn, topic, came)| (turn, topic.to_owned(), came));
    assert_eq!(found, expected);
    Ok(())
}
