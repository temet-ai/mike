use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use crate::test_db::TestDb;

use super::support::{
    boot_proxy, mailbox_redelivery_state, ok_response, primary_body, queue_mailbox_message,
    send_request, wait_for_session_row,
};

const MAIL: &str = "the build is red since noon";

enum Step {
    Mail(&'static str),
    Turn(&'static str),
}

#[derive(Default)]
struct Played {
    answered: Vec<bool>,
    bodies: Vec<String>,
    first_mail: Vec<(i32, bool, bool)>,
}

impl Played {
    fn copies_of(&self, text: &str) -> Vec<usize> {
        self.bodies
            .iter()
            .map(|body| body.matches(text).count())
            .collect()
    }
}

struct Table {
    client: reqwest::Client,
    proxy: String,
    inspect: String,
    pool: sqlx::PgPool,
    session: uuid::Uuid,
    mails: Vec<uuid::Uuid>,
    played: Played,
}

impl Table {
    async fn take(&mut self, step: &Step) -> anyhow::Result<()> {
        let (client, pool) = (&self.client, &self.pool);
        match step {
            Step::Mail(text) => self.mails.push(
                queue_mailbox_message(client, &self.inspect, pool, self.session, text).await?,
            ),
            Step::Turn(text) => {
                let id = self.session.to_string();
                let sent = send_request(client, &self.proxy, &id, &primary_body(text)).await;
                self.played.answered.push(sent.is_ok());
                if let Some(mail) = self.mails.first() {
                    let state = mailbox_redelivery_state(pool, *mail).await?;
                    self.played.first_mail.push(state);
                }
            }
        }
        Ok(())
    }
}

fn refusal(status: u16, kind: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({
        "type": "error",
        "error": {"type": kind, "message": "refused"}
    }))
}

fn overloaded_for_the_second() -> impl Fn(&Request) -> ResponseTemplate {
    let seen = AtomicUsize::new(0);
    move |_| {
        if seen.fetch_add(1, Ordering::SeqCst) == 1 {
            refusal(529, "overloaded_error")
        } else {
            ok_response()
        }
    }
}

async fn play(
    responder: impl Respond + 'static,
    redelivery: bool,
    plan: &[Step],
) -> anyhow::Result<Option<Played>> {
    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(None);
    };
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(responder)
        .mount(&mock)
        .await;
    let db = factory.acquire_isolated().await?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&db.database_url)
        .await?;
    sqlx::query(
        "INSERT INTO config.feature_toggles (key, enabled, operator_set)
         VALUES ('mailbox_redelivery', $1, true)
         ON CONFLICT (key) DO UPDATE SET enabled = EXCLUDED.enabled",
    )
    .bind(redelivery)
    .execute(&pool)
    .await?;
    let (_state, proxy, inspect, shutdown) = boot_proxy(&mock.uri(), &db.database_url).await?;
    let client = reqwest::Client::new();
    let session = uuid::Uuid::new_v4();
    let id = session.to_string();
    send_request(&client, &proxy, &id, &primary_body("init")).await?;
    wait_for_session_row(&pool, session).await?;

    let mut table = Table {
        client,
        proxy,
        inspect,
        pool: pool.clone(),
        session,
        mails: Vec::new(),
        played: Played::default(),
    };
    for step in plan {
        table.take(step).await?;
    }
    let mut played = table.played;
    played.bodies = mock
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|request| String::from_utf8_lossy(&request.body).into_owned())
        .collect();

    shutdown.cancel();
    pool.close().await;
    db.cleanup().await?;
    Ok(Some(played))
}

#[tokio::test]
async fn mail_on_a_refused_request_is_delivered_with_the_next_prompt() -> anyhow::Result<()> {
    let plan = [
        Step::Mail(MAIL),
        Step::Turn("one"),
        Step::Turn("two"),
        Step::Turn("three"),
    ];
    let Some(played) = play(overloaded_for_the_second(), false, &plan).await? else {
        return Ok(());
    };

    assert_eq!(played.answered, vec![false, true, true]);
    assert_eq!(played.copies_of(MAIL), vec![0, 1, 1, 0]);
    assert_eq!(played.first_mail[0], (0, false, false));
    assert_eq!(played.first_mail[1].0, 1);
    Ok(())
}

#[tokio::test]
async fn mail_on_a_request_refused_for_its_content_does_not_block_later_prompts()
-> anyhow::Result<()> {
    let too_long_with_the_mail = |request: &Request| {
        if String::from_utf8_lossy(&request.body).contains(MAIL) {
            refusal(400, "invalid_request_error")
        } else {
            ok_response()
        }
    };
    let plan = [
        Step::Mail(MAIL),
        Step::Turn("one"),
        Step::Turn("two"),
        Step::Turn("three"),
    ];
    let Some(played) = play(too_long_with_the_mail, true, &plan).await? else {
        return Ok(());
    };

    assert_eq!(played.answered, vec![false, true, true]);
    assert_eq!(played.first_mail[2].0, 1);
    Ok(())
}

#[tokio::test]
async fn mail_retried_after_more_mail_arrives_is_delivered_once() -> anyhow::Result<()> {
    let plan = [
        Step::Mail("letter-a"),
        Step::Mail("letter-b"),
        Step::Mail("letter-c"),
        Step::Mail("letter-d"),
        Step::Mail("letter-e"),
        Step::Turn("one"),
        Step::Mail("letter-f"),
        Step::Turn("one"),
        Step::Turn("two"),
    ];
    let Some(played) = play(overloaded_for_the_second(), false, &plan).await? else {
        return Ok(());
    };

    assert_eq!(played.answered, vec![false, true, true]);
    for letter in [
        "letter-a", "letter-b", "letter-c", "letter-d", "letter-e", "letter-f",
    ] {
        let copies = played.copies_of(letter);
        assert_eq!(copies[2..].iter().sum::<usize>(), 1, "{letter}: {copies:?}");
    }
    Ok(())
}
