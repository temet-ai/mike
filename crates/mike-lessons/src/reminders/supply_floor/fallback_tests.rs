use std::time::{Duration, Instant};

use anyhow::Context as _;
use mike_base::llm::decisions::ours::local::in_prompt;
use uuid::Uuid;

use super::commit::commit_with;
use super::rows::{ForPrompt, keep_for_prompt};
use super::rows_tests::{ready_session_in_project, reply, reply_with_situations, shared_db, stub};
use super::{Candidate, Context, POINT};
use crate::api::test_support::BlockedModel;
use crate::lesson_cache::assignment::take;
use crate::lesson_cache::{Choice, LeftAt};
use crate::lesson_delivery::considered::ConsideredRow;
use crate::llm::decisions::breaker::{OPEN_AFTER, SHARED};
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::trace::confirm_sent_lessons;
use crate::llm::decisions::typed_stub;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::{AsSent, SuppliedLesson};
use crate::store::persistence::test_support::{TestDbHandle, seed_project, seed_session_turns};

const TEXT: &str = "Run the narrow test first";
const LIMIT: Duration = Duration::from_secs(10);

type Offer = (i64, bool);

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct Effect {
    question_key: Option<String>,
    action: String,
    overridden_by: Option<String>,
    status: String,
    receipt: Option<String>,
    outcome: String,
}

fn effect(lesson: i64, (action, overridden_by): (&str, Option<&str>), outcome: &str) -> Effect {
    Effect {
        question_key: Some(format!("lesson_{lesson}")),
        action: action.to_owned(),
        overridden_by: overridden_by.map(str::to_owned),
        status: "intended".to_owned(),
        receipt: None,
        outcome: outcome.to_owned(),
    }
}

fn candidate((id, situational): &Offer) -> Candidate<'_> {
    Candidate {
        id: *id,
        kind: "correction",
        text: TEXT,
        situational: *situational,
        topic_line: false,
    }
}

struct World {
    _db: TestDbHandle,
    persist: PersistHandle,
    session: String,
    request: i64,
    plain: i64,
    situational: i64,
}

impl World {
    async fn new() -> anyhow::Result<Self> {
        let db = shared_db().await?;
        let persist = db.persist().await?;
        let path = format!("/fallback/{}", Uuid::new_v4());
        let project = seed_project(persist.pool(), &path).await?;
        let session = ready_session_in_project(&persist, project).await?;
        seed_session_turns(persist.pool(), &session, project, 1).await?;
        let request = sqlx::query_scalar(
            "SELECT max(r.id) FROM requests.requests r JOIN sessions.sessions s ON s.id = r.session_id
              WHERE s.session_uuid = $1::uuid",
        )
        .bind(&session)
        .fetch_one(persist.pool())
        .await?;
        let mut lessons: Vec<(bool, i64)> = sqlx::query_as(
            "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id)
             SELECT $1, k.id, t.text, s.id
               FROM memory.lesson_kinds k, memory.lesson_stages s,
                    (VALUES ($2::text), ('Check the packaged binary on a release')) t(text)
              WHERE k.code = 'correction' AND s.code = 'daily'
             RETURNING text = $2::text, id",
        )
        .bind(project)
        .bind(TEXT)
        .fetch_all(persist.pool())
        .await?;
        lessons.sort_unstable();
        let [(false, situational), (true, plain)] = lessons[..] else {
            anyhow::bail!("two lessons are needed");
        };
        Ok(Self {
            _db: db,
            persist,
            session,
            request,
            plain,
            situational,
        })
    }

    async fn prompt(&self, decider: &Decider) -> ForPrompt<Offer> {
        let context = Context {
            session: &self.session,
            text: "editing the parser",
            ..Context::default()
        };
        let offers = vec![(self.plain, false), (self.situational, true)];
        let kept = keep_for_prompt(Some(decider), context, offers, candidate);
        in_prompt(Uuid::new_v4(), tokio::time::Instant::now() + LIMIT, kept).await
    }

    async fn effects(&self, wanted: usize) -> anyhow::Result<Vec<Effect>> {
        let read = async {
            loop {
                let found: Vec<Effect> = sqlx::query_as(
                    "SELECT i.question_key, e.action, e.overridden_by, e.status, e.receipt, a.outcome
                       FROM decisions.effects e
                       JOIN decisions.attempts a ON a.id = e.attempt_id
                       JOIN decisions.opportunities o ON o.id = a.opportunity_id
                       JOIN sessions.sessions s ON s.id = o.session_id
                       LEFT JOIN decisions.items i ON i.id = e.item_id
                      WHERE s.session_uuid = $1::uuid ORDER BY e.action DESC, i.question_key",
                )
                .bind(&self.session)
                .fetch_all(self.persist.pool())
                .await?;
                if found.len() >= wanted {
                    return anyhow::Ok(found);
                }
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(LIMIT, read)
            .await
            .context("the effects were not written")?
    }

    async fn supply(&self) -> anyhow::Result<i64> {
        let chosen = ConsideredRow {
            lesson_id: self.plain,
            revision: 1,
            situational: false,
            left_at: LeftAt::Chosen,
            score: 0.4,
            inputs: None,
            draw: None,
        };
        commit_with(None, &self.session, &[chosen]);
        let supplied = SuppliedLesson {
            lesson_id: self.plain,
            route: "tether",
            score: Some(0.4),
            choice: Some(Choice::TEXT),
            supplies: None,
            sent_by: take(&self.session, self.plain),
            as_sent: Some(AsSent {
                text: TEXT.to_owned(),
                revision: None,
                at_step: false,
            }),
        };
        let session = Uuid::parse_str(&self.session)?;
        self.persist
            .lessons()
            .insert_supplied_lessons(self.request, session, &[supplied], Default::default())
            .await?;
        let (item, known): (i64, bool) = sqlx::query_as(
            "SELECT id, decision_known FROM memory.supplied_items
              WHERE request_id = $1 AND lesson_id = $2",
        )
        .bind(self.request)
        .bind(self.plain)
        .fetch_one(self.persist.pool())
        .await?;
        assert!(known);
        Ok(item)
    }

    async fn credited_or_taught(&self) -> anyhow::Result<(i64, i64, i64)> {
        Ok(sqlx::query_as(
            "WITH mine AS (
                 SELECT i.id, i.item_key, a.record_id
                   FROM decisions.items i
                   JOIN decisions.opportunities o ON o.id = i.opportunity_id
                   JOIN decisions.attempts a ON a.opportunity_id = o.id
                   JOIN sessions.sessions s ON s.id = o.session_id
                  WHERE s.session_uuid = $1::uuid)
             SELECT (SELECT count(*) FROM decisions.attempt_answers w
                      WHERE w.item_id IN (SELECT id FROM mine) AND w.answer IS NOT NULL),
                    (SELECT count(*) FROM decisions.records r
                      WHERE r.id IN (SELECT record_id FROM mine) AND r.applied <> 'none'),
                    (SELECT count(*) FROM decisions.evidence e
                      WHERE e.item_key IN (SELECT item_key FROM mine))",
        )
        .bind(&self.session)
        .fetch_one(self.persist.pool())
        .await?)
    }
}

#[tokio::test]
async fn a_lesson_sent_after_a_timeout_names_the_fallback_and_counts_once_a_request_carried_it()
-> anyhow::Result<()> {
    let world = World::new().await?;
    let model = BlockedModel::start(200, reply(&[])).await?;
    let mut overlay = typed_stub::overlay(&model.base);
    typed_stub::answer_within(&mut overlay, Duration::from_millis(50));
    let decider = Decider::with_mode(&world.persist, &overlay, POINT, DecisionMode::On);

    let kept = world.prompt(&decider).await;
    assert_eq!(kept.rows, [(world.plain, false)]);
    assert_eq!(kept.no_answer, 1);

    let offered = [
        effect(world.plain, ("sent", Some("fallback")), "timeout"),
        effect(world.situational, ("no_answer", None), "timeout"),
    ];
    assert_eq!(world.effects(2).await?, offered);
    confirm_sent_lessons(&world.persist).await?;
    assert_eq!(world.effects(2).await?, offered, "an offer is no delivery");

    let item = world.supply().await?;
    confirm_sent_lessons(&world.persist).await?;
    let [sent, waiting] = offered;
    let arrived = Effect {
        status: "delivered".to_owned(),
        receipt: Some(format!("supplied_item:{item}")),
        ..sent
    };
    assert_eq!(world.effects(2).await?, [arrived, waiting]);
    assert_eq!(world.credited_or_taught().await?, (0, 0, 0));
    Ok(())
}

#[tokio::test]
async fn a_lesson_sent_while_the_breaker_is_open_names_the_fallback() -> anyhow::Result<()> {
    let world = World::new().await?;
    let model = BlockedModel::start(200, reply(&[])).await?;
    let overlay = typed_stub::overlay(&model.base);
    let decider = Decider::with_mode(&world.persist, &overlay, POINT, DecisionMode::On);
    let past_this_test = Instant::now() + Duration::from_secs(600);
    for _ in 0..OPEN_AFTER {
        let _ = SHARED.failed(past_this_test);
    }

    let kept = world.prompt(&decider).await;
    SHARED.succeeded();
    assert_eq!(kept.rows, [(world.plain, false)]);
    assert_eq!(model.calls(), 0);
    let offered = [
        effect(world.plain, ("sent", Some("fallback")), "breaker_open"),
        effect(world.situational, ("no_answer", None), "breaker_open"),
    ];
    assert_eq!(world.effects(2).await?, offered);
    Ok(())
}

#[tokio::test]
async fn a_compared_answer_that_decides_nothing_records_no_fallback() -> anyhow::Result<()> {
    let world = World::new().await?;
    let answers = reply_with_situations(&[
        (world.plain, 0.2, None),
        (world.situational, 0.9, Some(0.9)),
    ]);
    let model = stub(200, answers).await;
    let overlay = typed_stub::overlay(&model.uri());
    let decider = Decider::with_mode(&world.persist, &overlay, POINT, DecisionMode::Shadow);

    let kept = world.prompt(&decider).await;
    assert_eq!(kept.rows, [(world.plain, false)]);
    let effects = world.effects(1).await?;
    let said: Vec<_> = effects
        .iter()
        .map(|one| (one.action.as_str(), one.overridden_by.as_deref()))
        .collect();
    assert_eq!(said, [("none", None)]);
    Ok(())
}
