use chrono::Utc;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::{trace, typed_stub};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db};
use crate::wright::watch::logs::LogLine;
use crate::wright::watch::logs_template::POINT;

fn text(message: &str) -> LogLine {
    LogLine {
        at: Utc::now(),
        level: "WARN".to_owned(),
        target: "proxy_forward::route".to_owned(),
        message: message.to_owned(),
        raw: message.to_owned(),
        origin: None,
    }
}

fn groups(lines: &[LogLine]) -> Groups<'_> {
    super::super::logs_identity::grouped(lines.iter())
}

#[test]
fn pair_key_does_not_depend_on_the_order() {
    assert_eq!(pair_key("t", "a", "b"), pair_key("t", "b", "a"));
    assert_ne!(pair_key("t", "a", "b"), pair_key("u", "a", "b"));
}

#[test]
fn may_be_one_needs_like_words_and_the_same_failure() {
    let (a, b) = ("the leg of east is down", "the leg of west is down");
    assert!(may_be_one(a, b));
    assert!(!may_be_one(a, "pool timed out"));
    assert!(!may_be_one(
        "leg failed error=refused",
        "leg failed error=reset"
    ));
}

#[test]
fn numbers_say_where_two_texts_differ() {
    let found = numbers("the leg of east is down", "the leg of west is down");
    assert_eq!(found["words_in_place"], 5.0 / 6.0);
    assert_eq!(found["same_start"], 0.5);
    assert_eq!(found["same_end"], 2.0 / 6.0);
    assert_eq!(found["length_ratio"], 1.0);
}

#[test]
fn a_text_that_is_already_the_one_for_both_keeps_every_line() {
    let lines = [
        text("the leg of \"any\" is down"),
        text("the leg of west is down"),
    ];
    let mut found = groups(&lines);
    let pairs = open_pairs(&found);
    let (a, b) = &pairs[0];
    let both = text_of_both(a, b).unwrap_or_default();
    let mut places = Places::default();
    places.join(&mut found, (a.clone(), b.clone()), both.clone());
    let left: Vec<(&str, usize)> = found
        .iter()
        .map(|(key, lines)| (key.1.as_str(), lines.len()))
        .collect();
    assert_eq!(left, [(both.as_str(), 2)]);
    assert_eq!(places.of(a), places.of(b));
}

struct World {
    db: TestDbHandle,
    persist: PersistHandle,
    server: MockServer,
    lines: Vec<LogLine>,
}

impl World {
    async fn with(legs: &[&str]) -> anyhow::Result<Option<Self>> {
        let Some(db) = acquire_ephemeral_db().await? else {
            return Ok(None);
        };
        Ok(Some(Self {
            persist: db.persist().await?,
            db,
            server: MockServer::start().await,
            lines: legs
                .iter()
                .map(|leg| text(&format!("the leg of {leg} is down")))
                .collect(),
        }))
    }

    async fn says(&self, status: u16, chance: f64) {
        self.server.reset().await;
        let answer = json!({ "type": "noul", "noul": chance });
        let reply = json!({ "model": "small-1", "answers": { SAME: answer } });
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).set_body_json(reply))
            .mount(&self.server)
            .await;
    }

    fn decider(&self, mode: DecisionMode) -> Decider {
        let overlay = typed_stub::overlay(&self.server.uri());
        Decider::with_mode(&self.persist, &overlay, POINT, mode)
    }

    async fn calls(&self) -> usize {
        let received = self.server.received_requests().await;
        received.map_or(0, |requests| requests.len())
    }

    async fn pass(&self, log_check: Uuid) -> (Vec<(String, usize)>, usize) {
        let before = self.calls().await;
        let decider = self.decider(DecisionMode::On);
        let left = joined(&decider, groups(&self.lines), log_check).await;
        trace::settled(&self.persist).await;
        let named = left
            .iter()
            .map(|(key, lines)| (key.1.clone(), lines.len()))
            .collect();
        (named, self.calls().await - before)
    }

    async fn effects(&self) -> anyhow::Result<Vec<(String, String, Option<String>)>> {
        Ok(sqlx::query_as(
            "SELECT action, status, receipt FROM decisions.effects WHERE consumer = $1 ORDER BY id",
        )
        .bind(CONSUMER)
        .fetch_all(self.persist.pool())
        .await?)
    }

    async fn close(self) -> anyhow::Result<()> {
        self.persist.pool().close().await;
        self.db.cleanup().await
    }
}

#[tokio::test]
async fn sure_pairs_become_one_group_and_their_answers_are_kept() -> anyhow::Result<()> {
    let Some(world) = World::with(&["east", "north", "west"]).await? else {
        return Ok(());
    };
    world.says(200, JOINS_FROM).await;
    let one = vec![("the leg of … is down".to_owned(), 3)];
    let (first, later) = (Uuid::new_v4(), Uuid::new_v4());
    assert_eq!(world.pass(first).await, (one.clone(), 2));
    assert_eq!(confirm_joined(&world.persist, first, 7).await?, 2);
    assert_eq!(world.pass(later).await, (one.clone(), 0));
    KNOWN.forget_all();
    assert_eq!(world.pass(later).await, (one, 0), "the records know it too");
    let join = |status: &str, receipt: Option<&str>| {
        let receipt = receipt.map(str::to_owned);
        (JOIN.to_owned(), status.to_owned(), receipt)
    };
    let (arrived, waits) = (
        join("delivered", Some("check_run:7")),
        join("intended", None),
    );
    assert_eq!(
        world.effects().await?,
        [arrived.clone(), arrived, waits.clone(), waits]
    );
    world.close().await
}

#[tokio::test]
async fn an_unsure_pair_stays_apart_and_is_not_asked_about_again() -> anyhow::Result<()> {
    let Some(world) = World::with(&["east", "west"]).await? else {
        return Ok(());
    };
    world.says(200, 0.79).await;
    for calls in [1, 0] {
        let (left, asked) = world.pass(Uuid::new_v4()).await;
        assert_eq!((left.len(), asked), (2, calls));
    }
    world.says(200, 0.99).await;
    let shadow = world.decider(DecisionMode::Shadow);
    let left = joined(&shadow, groups(&world.lines), Uuid::new_v4()).await;
    assert_eq!(left.len(), 2, "only a point that is on joins them");
    world.close().await
}

#[tokio::test]
async fn a_pass_stops_asking_when_the_model_is_gone_and_the_next_one_asks() -> anyhow::Result<()> {
    let Some(world) = World::with(&["east", "north", "west"]).await? else {
        return Ok(());
    };
    world.says(503, 0.99).await;
    let (left, asked) = world.pass(Uuid::new_v4()).await;
    assert_eq!((left.len(), asked), (3, 1));
    world.says(200, 0.99).await;
    let (left, asked) = world.pass(Uuid::new_v4()).await;
    assert_eq!((left.len(), asked), (1, 2));
    world.close().await
}
