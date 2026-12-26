use chrono::{DateTime, Duration};
use serde_json::json;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::evidence::{REPLY_ACTION, Received, StatedReply};
use super::*;
use crate::llm::decisions::learning::cutoffs::Cutoffs;
use crate::llm::decisions::learning::model::{Input, Kind, Model};
use crate::llm::decisions::learning::run_store::{Applied, Asked as AskedQuestion, applied};
use crate::llm::decisions::learning::{put_in_force_by_hand, served, upsert_examples};
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::{trace, typed_stub};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_fitted_model};

fn which() -> AskedQuestion {
    AskedQuestion {
        point: POINT.to_owned(),
        variant: QUESTION_SET.to_owned(),
        axis: WHICH.to_owned(),
        newest_example: 0,
    }
}

fn by_the_words_they_share() -> Model {
    let input = |name: &str| Input {
        name: name.to_owned(),
        always: false,
        low: 0.0,
        high: 1.0,
        spread: 1.0,
    };
    Model {
        kind: Kind::Ranked,
        inputs: vec![input("overlap"), input("none")],
        answers: Vec::new(),
        weights: vec![vec![40.0, 0.0]],
        base: vec![0.0],
        temperature: 1.0,
        decides_from: 0.6,
        cutoffs: Cutoffs::none_needed(),
    }
}

async fn kept(persist: &PersistHandle, model: &Model) -> anyhow::Result<i64> {
    seed_fitted_model(persist.pool(), (POINT, QUESTION_SET, WHICH), model).await
}

async fn put_in_force(persist: &PersistHandle, artifact: Option<i64>) -> anyhow::Result<()> {
    anyhow::ensure!(put_in_force_by_hand(persist, &which(), artifact, "a test").await?);
    served::reload(persist).await?;
    Ok(())
}

struct Letters {
    asker: Uuid,
    replier: Uuid,
    received: Vec<Candidate>,
}

async fn session(persist: &PersistHandle) -> anyhow::Result<Uuid> {
    let session = Uuid::new_v4();
    persist
        .launch()
        .ensure_session_exists(&session.to_string())
        .await?;
    Ok(session)
}

async fn mail(persist: &PersistHandle, to: Uuid, from: Uuid, body: &str) -> anyhow::Result<Uuid> {
    let message = Uuid::new_v4();
    persist
        .launch()
        .insert_message(message, to, Some(from), body)
        .await?
        .ok_or_else(|| anyhow::anyhow!("mail was not queued"))?;
    Ok(message)
}

async fn two_open_letters(persist: &PersistHandle) -> anyhow::Result<Letters> {
    let (asker, replier) = (session(persist).await?, session(persist).await?);
    let bodies = ["Please repair the parser", "Is the gate green?"];
    let first = mail(persist, replier, asker, bodies[0]).await?;
    let second = mail(persist, replier, asker, bodies[1]).await?;
    let received = [first, second]
        .into_iter()
        .zip(bodies)
        .zip(0..)
        .map(|((id, body), minutes)| Candidate {
            id,
            queued_at: DateTime::UNIX_EPOCH + Duration::minutes(minutes),
            body: body.to_owned(),
            came_after_last_sent: false,
        })
        .collect();
    Ok(Letters {
        asker,
        replier,
        received,
    })
}

fn written_at() -> DateTime<chrono::Utc> {
    DateTime::UNIX_EPOCH + Duration::minutes(9)
}

impl Letters {
    async fn its_sender_names_the_first_letter(
        &self,
        persist: &PersistHandle,
        message: Uuid,
        body: &str,
    ) -> anyhow::Result<()> {
        let from_session_id: i64 = sqlx::query_scalar(
            "SELECT from_session_id FROM mailbox.messages WHERE message_uuid = $1",
        )
        .bind(message)
        .fetch_one(persist.pool())
        .await?;
        let received = self.received.iter().map(|letter| Received {
            id: letter.id,
            queued_at: letter.queued_at,
            body: letter.body.clone(),
        });
        let stated = StatedReply {
            message_uuid: message,
            queued_at: written_at(),
            body: body.to_owned(),
            from_session_id,
            group_key: format!("session:{from_session_id}"),
            parent: Some(self.received[0].id),
            source_key: format!("message:{message}"),
            stated_by: REPLY_ACTION.to_owned(),
            last_sent_at: None,
            received: sqlx::types::Json(received.collect()),
        };
        let example = evidence::example(&stated);
        let example = example.ok_or_else(|| anyhow::anyhow!("the reply is no example"))?;
        let synced = upsert_examples(persist, &[example]).await?;
        anyhow::ensure!(synced.added == 1, "{synced:?}");
        Ok(())
    }

    async fn answered(
        &self,
        decider: &Decider,
        body: &str,
    ) -> anyhow::Result<(Uuid, Option<Uuid>)> {
        let persist = decider.persist();
        let message = mail(persist, self.asker, self.replier, body).await?;
        let reply = Reply {
            id: Some(message),
            body,
            written_at: written_at(),
        };
        let linked = link(decider, &reply, &self.received).await;
        let parent = answer_of(&linked, decider.applies()).in_reply_to;
        if let Some(parent) = parent {
            persist
                .launch()
                .attach_reply(message, parent, self.asker, self.replier)
                .await?;
        }
        trace::settled(persist).await;
        evidence::confirm_linked(persist).await?;
        self.its_sender_names_the_first_letter(persist, message, body)
            .await?;
        Ok((message, parent))
    }
}

async fn model_that_picks_the_newest() -> MockServer {
    let server = MockServer::start().await;
    let answer =
        json!({"type": "choice", "choice": "m2", "probabilities": {"m2": 0.9, "none": 0.1}});
    let body = json!({
        "model": "small-1",
        "answers": {WHICH: answer},
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.0}
    });
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn a_fitted_model_links_is_measured_and_taken_back_and_no_reply_loses_its_link()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = model_that_picks_the_newest().await;
    let overlay = typed_stub::overlay(&server.uri());
    let decider = Decider::with_mode(&persist, &overlay, POINT, DecisionMode::On);
    let asked = async || server.received_requests().await.map_or(0, |all| all.len());
    let letters = two_open_letters(&persist).await?;
    let (older, newest) = (letters.received[0].id, letters.received[1].id);
    let artifact = kept(&persist, &by_the_words_they_share()).await?;

    put_in_force(&persist, Some(artifact)).await?;
    let (message, parent) = letters.answered(&decider, "The parser is repaired").await?;
    assert_eq!(parent, Some(older));
    assert_eq!(asked().await, 0, "the fitted model answers alone");
    let counted = Applied {
        item_key: format!("message:{message}"),
        answer: "m1".to_owned(),
        acted_on: Some("m1".to_owned()),
    };
    let in_use = applied(&persist, &which(), artifact, false).await?;
    assert_eq!(in_use, [counted]);

    let (_, unsure) = letters.answered(&decider, "Fine by me").await?;
    assert_eq!(unsure, Some(newest), "unsure, so the usual answer links it");
    assert_eq!(asked().await, 1);

    put_in_force(&persist, None).await?;
    let (_, after) = letters
        .answered(&decider, "The parser is repaired again")
        .await?;
    assert_eq!(
        after,
        Some(newest),
        "taken back, and the reply still has a link"
    );
    assert_eq!(asked().await, 2);
    let in_use = applied(&persist, &which(), artifact, false).await?;
    assert_eq!(
        in_use.len(),
        1,
        "neither the unsure answer nor the reply after it was taken back"
    );
    persist.pool().close().await;
    db.cleanup().await
}
