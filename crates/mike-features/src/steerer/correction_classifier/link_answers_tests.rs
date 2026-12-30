use chrono::Utc;
use serde_json::{Value, json};
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{ANSWERS_TURN, ask};
use crate::judge_worker::ownership_test_support::seed_turns;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::{trace, typed_stub};
use crate::steerer::correction_classifier::POINT;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::reply_links::{EARLIER, LATER, TYPED_AHEAD};
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db};

const LINKED_MESSAGE: &str = "INSERT INTO memory.reply_links
        (message_id, session_id, later_turn_id, earlier_turn_id, read_as, is_quoted, open_because, read_at)
 SELECT start_request_id, session_id, $2, $3, 'the_later_exchange', false, $4, now()
   FROM memory.operator_turns WHERE id = $1 RETURNING message_id";
const IS_GENUINE: &str = "WITH said AS (
     UPDATE memory.operator_turns SET opened_by = 'operator' WHERE id = $1 RETURNING id)
 UPDATE memory.turn_facts f SET prompt_kind = 'genuine' FROM said WHERE f.operator_turn_id = said.id";

struct World {
    db: TestDbHandle,
    persist: PersistHandle,
    server: MockServer,
    message: i64,
}

type InForce = (String, String, bool, bool);

impl World {
    async fn with_a_link(open_because: Option<&str>) -> anyhow::Result<Option<Self>> {
        let Some(db) = acquire_ephemeral_db().await? else {
            return Ok(None);
        };
        let persist = db.persist().await?;
        let turns = seed_turns(&persist, 3).await?;
        let [earlier, later, said] = turns[..] else {
            anyhow::bail!("three turns are seeded");
        };
        sqlx::query(IS_GENUINE)
            .bind(said)
            .execute(persist.pool())
            .await?;
        let message = sqlx::query_scalar(LINKED_MESSAGE)
            .bind(said)
            .bind(later)
            .bind(earlier)
            .bind(open_because)
            .fetch_one(persist.pool())
            .await?;
        Ok(Some(Self {
            db,
            persist,
            server: MockServer::start().await,
            message,
        }))
    }

    async fn says(&self, status: u16, choice: &str, share: f64) {
        self.server.reset().await;
        let answer =
            json!({ "type": "choice", "choice": choice, "probabilities": { choice: share } });
        let reply = json!({ "model": "small-1", "answers": { ANSWERS_TURN: answer } });
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).set_body_json(reply))
            .mount(&self.server)
            .await;
    }

    async fn pass(&self) -> anyhow::Result<usize> {
        let overlay = typed_stub::overlay(&self.server.uri());
        let decider = Decider::with_mode(&self.persist, &overlay, POINT, DecisionMode::On);
        let before = self.calls().await;
        ask(&decider, Utc::now()).await?;
        trace::settled(&self.persist).await;
        Ok(self.calls().await - before)
    }

    async fn calls(&self) -> usize {
        let received = self.server.received_requests().await;
        received.map_or(0, |requests| requests.len())
    }

    async fn in_force(&self) -> anyhow::Result<InForce> {
        Ok(sqlx::query_as(
            "SELECT v.says, v.source, v.is_open, k.asked_at IS NOT NULL
               FROM memory.reply_links_v v JOIN memory.reply_links k USING (message_id)
              WHERE v.message_id = $1",
        )
        .bind(self.message)
        .fetch_one(self.persist.pool())
        .await?)
    }

    async fn recorded(&self) -> anyhow::Result<Vec<(String, String, String, Value)>> {
        Ok(sqlx::query_as(
            "SELECT o.eligibility, t.origin, e.action, e.effective
               FROM decisions.effects e
               JOIN decisions.attempts t ON t.id = e.attempt_id
               JOIN decisions.opportunities o ON o.id = t.opportunity_id
              WHERE e.destination = 'request:' || $1 ORDER BY e.id",
        )
        .bind(self.message)
        .fetch_all(self.persist.pool())
        .await?)
    }

    async fn close(self) -> anyhow::Result<()> {
        self.persist.pool().close().await;
        self.db.cleanup().await
    }
}

fn in_force(says: &str, source: &str, is_open: bool, is_asked: bool) -> InForce {
    (says.to_owned(), source.to_owned(), is_open, is_asked)
}

fn record(
    eligibility: &str,
    origin: &str,
    action: &str,
    says: &str,
) -> (String, String, String, Value) {
    let [eligibility, origin, action] = [eligibility, origin, action].map(str::to_owned);
    (eligibility, origin, action, json!(says))
}

#[tokio::test]
async fn an_open_link_follows_a_sure_answer_once_the_model_can_be_reached() -> anyhow::Result<()> {
    let Some(world) = World::with_a_link(Some(TYPED_AHEAD)).await? else {
        return Ok(());
    };
    world.says(503, EARLIER, 0.9).await;
    assert_eq!(world.pass().await?, 1);
    assert_eq!(
        world.in_force().await?,
        in_force(LATER, "order", true, false)
    );

    world.says(200, EARLIER, 0.9).await;
    assert_eq!(world.pass().await?, 1);
    assert_eq!(
        world.in_force().await?,
        in_force(EARLIER, "fitted_model", false, true)
    );
    assert_eq!(world.pass().await?, 0, "a link is asked about once");
    assert_eq!(
        world.recorded().await?,
        [
            record("eligible", "fresh", "none", LATER),
            record("eligible", "fresh", "link", EARLIER),
        ]
    );
    world.close().await
}

#[tokio::test]
async fn an_unsure_answer_leaves_the_link_open_and_is_not_asked_for_again() -> anyhow::Result<()> {
    let Some(world) = World::with_a_link(Some(TYPED_AHEAD)).await? else {
        return Ok(());
    };
    world.says(200, EARLIER, 0.79).await;
    assert_eq!(world.pass().await?, 1);
    assert_eq!(
        world.in_force().await?,
        in_force(LATER, "order", true, true)
    );
    assert_eq!(world.pass().await?, 0);
    world.close().await
}

#[tokio::test]
async fn a_link_that_the_text_settles_is_put_to_no_model() -> anyhow::Result<()> {
    let Some(world) = World::with_a_link(None).await? else {
        return Ok(());
    };
    world.says(200, EARLIER, 0.99).await;
    assert_eq!(world.pass().await?, 0);
    assert_eq!(
        world.in_force().await?,
        in_force(LATER, "order", false, true)
    );
    assert_eq!(
        world.recorded().await?,
        [record("settled_by_rule", "rule", "none", LATER)]
    );
    world.close().await
}
