use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;

use super::*;

use crate::llm::decisions::typed_stub;

const SLOW: &str = "this check takes long";
const PATIENCE: Duration = Duration::from_secs(10);
const DECISION_LIMIT: Duration = Duration::from_secs(30);

struct SlowJev {
    url: String,
    asked: watch::Sender<usize>,
    open: watch::Sender<bool>,
}

async fn wake(State(jev): State<Arc<SlowJev>>, body: String) -> Json<Value> {
    jev.asked.send_modify(|asked| *asked += 1);
    if body.contains(SLOW) {
        let _ = jev.open.subscribe().wait_for(|open| *open).await;
    }
    Json(json!({
        "model": "small-1",
        "answers": {"wake": {"type": "choice", "choice": "wake", "probabilities": {"wake": 0.9}}},
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    }))
}

impl SlowJev {
    async fn start() -> anyhow::Result<Arc<Self>> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let jev = Arc::new(Self {
            url: format!("http://{}", listener.local_addr()?),
            asked: watch::Sender::new(0),
            open: watch::Sender::new(false),
        });
        let router = axum::Router::new()
            .route(typed_stub::PATH, axum::routing::post(wake))
            .with_state(jev.clone());
        tokio::spawn(async move { axum::serve(listener, router).await });
        Ok(jev)
    }

    async fn asked(&self, times: usize) -> anyhow::Result<()> {
        within(self.asked.subscribe().wait_for(|asked| *asked >= times)).await??;
        Ok(())
    }

    fn answers(&self) {
        self.open.send_replace(true);
    }
}

async fn within<T>(waited: impl Future<Output = T>) -> anyhow::Result<T> {
    Ok(tokio::time::timeout(PATIENCE, waited).await?)
}

async fn slow_fleet() -> anyhow::Result<Option<(Fleet, Arc<SlowJev>)>> {
    let jev = SlowJev::start().await?;
    let Some(f) = fleet_with(Some(&jev.url)).await? else {
        return Ok(None);
    };
    let mut toggles = (*f.env.state.in_force.toggles()).clone();
    toggles.decisions = true;
    f.env.state.in_force.set_toggles(toggles);
    f.env
        .state
        .in_force
        .update_settings(|settings| typed_stub::answer_within(settings, DECISION_LIMIT));
    Ok(Some((f, jev)))
}

fn mail(
    f: &Fleet,
    (from, to): (&Seat, &str),
    message: &str,
) -> impl Future<Output = (StatusCode, Value)> + Send + 'static {
    titled(f, (from, to), message, None)
}

fn titled(
    f: &Fleet,
    (from, to): (&Seat, &str),
    message: &str,
    subject: Option<&str>,
) -> impl Future<Output = (StatusCode, Value)> + Send + 'static {
    let body = PostSessionMessageBody {
        from_session_id: Some(from.session.to_string()),
        unsigned: false,
        message: message.to_owned(),
        thread_id: None,
        in_reply_to: None,
        reply_origin: None,
        subject: subject.map(str::to_owned),
        tags: None,
        context: Vec::new(),
    };
    let sent = post_session_message(State(f.env.state.clone()), Path(to.to_owned()), Json(body));
    async move { read(sent.await).await }
}

async fn claimable(f: &Fleet, to: &Seat) -> anyhow::Result<Vec<String>> {
    Ok(f.env
        .persist
        .fleet()
        .claim_channel_messages_honouring(to.session, 10, true, None)
        .await?
        .into_iter()
        .map(|row| row.body)
        .collect())
}

#[tokio::test]
async fn mail_to_another_session_overtakes_a_slow_wake_check() -> anyhow::Result<()> {
    let Some((f, jev)) = slow_fleet().await? else {
        return Ok(());
    };
    let t2 = f.t2.session.to_string();
    let first = tokio::spawn(mail(&f, (&f.t1, &t2), SLOW));
    jev.asked(1).await?;

    let lead = f.lead.session.to_string();
    let (status, body) = within(mail(&f, (&f.t1, &lead), "to the coordinator")).await?;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(claimable(&f, &f.lead).await?, ["to the coordinator"]);
    let t1 = f.t1.session.to_string();
    let (status, body) = within(mail(&f, (&f.t2, &t1), "to a checked seat")).await?;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(claimable(&f, &f.t1).await?, ["to a checked seat"]);
    assert!(claimable(&f, &f.t2).await?.is_empty());

    jev.answers();
    let (status, body) = within(first).await??;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(claimable(&f, &f.t2).await?, [SLOW]);
    f.env.cleanup().await
}

async fn stored(f: &Fleet, message: &str) -> anyhow::Result<()> {
    within(async {
        loop {
            let found: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM mailbox.messages WHERE body = $1)",
            )
            .bind(message)
            .fetch_one(f.env.persist.pool())
            .await?;
            if found {
                return anyhow::Ok(());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await?
}

#[tokio::test]
async fn mail_to_the_same_session_stays_behind_a_slow_wake_check() -> anyhow::Result<()> {
    let Some((f, jev)) = slow_fleet().await? else {
        return Ok(());
    };
    let t2 = f.t2.session.to_string();
    let first = tokio::spawn(mail(&f, (&f.t1, &t2), SLOW));
    jev.asked(1).await?;
    let second = tokio::spawn(mail(&f, (&f.lead, &t2), "never checked"));
    stored(&f, "never checked").await?;
    let third = tokio::spawn(mail(&f, (&f.t1, &t2), "checked at once"));
    jev.asked(2).await?;
    stored(&f, "checked at once").await?;
    assert!(claimable(&f, &f.t2).await?.is_empty());

    jev.answers();
    for sent in [first, second, third] {
        let (status, body) = within(sent).await??;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    assert_eq!(
        claimable(&f, &f.t2).await?,
        [SLOW, "never checked", "checked at once"]
    );
    f.env.cleanup().await
}

#[tokio::test]
async fn mail_to_the_whole_fleet_answers_before_a_slow_wake_check_and_keeps_its_place()
-> anyhow::Result<()> {
    let Some((f, jev)) = slow_fleet().await? else {
        return Ok(());
    };
    let broadcast = titled(&f, (&f.t1, "fleet"), SLOW, Some("heads up"));
    let (status, body) = within(broadcast).await?;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(claimable(&f, &f.lead).await?, [SLOW]);

    let t2 = f.t2.session.to_string();
    let after = tokio::spawn(mail(&f, (&f.lead, &t2), "after the broadcast"));
    stored(&f, "after the broadcast").await?;
    assert!(claimable(&f, &f.t2).await?.is_empty());
    jev.answers();
    let (status, body) = within(after).await??;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(claimable(&f, &f.t2).await?, [SLOW, "after the broadcast"]);
    f.env.cleanup().await
}

async fn first_two_releases_fail(f: &Fleet) -> anyhow::Result<()> {
    for statement in [
        "CREATE SEQUENCE mailbox.test_releases",
        "CREATE FUNCTION mailbox.test_fail_release() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF nextval('mailbox.test_releases') <= 2 THEN
                 RAISE EXCEPTION 'the database refuses the release';
             END IF;
             RETURN NEW;
         END $$",
        "CREATE TRIGGER test_fail_release BEFORE UPDATE ON mailbox.messages FOR EACH ROW
         WHEN (OLD.held_until_turn AND NOT NEW.held_until_turn)
         EXECUTE FUNCTION mailbox.test_fail_release()",
    ] {
        sqlx::query(statement).execute(f.env.persist.pool()).await?;
    }
    Ok(())
}

#[tokio::test]
async fn mail_whose_release_fails_is_released_later_once_and_in_its_place() -> anyhow::Result<()> {
    let Some((f, jev)) = slow_fleet().await? else {
        return Ok(());
    };
    first_two_releases_fail(&f).await?;
    let t2 = f.t2.session.to_string();
    let first = tokio::spawn(mail(&f, (&f.t1, &t2), SLOW));
    jev.asked(1).await?;
    let second = tokio::spawn(mail(&f, (&f.lead, &t2), "never checked"));
    stored(&f, "never checked").await?;
    let third = tokio::spawn(mail(&f, (&f.lead, &t2), "behind it"));
    stored(&f, "behind it").await?;

    jev.answers();
    for sent in [first, second, third] {
        let (status, body) = within(sent).await??;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let mut arrived = Vec::new();
    within(async {
        while arrived.len() < 3 {
            arrived.extend(claimable(&f, &f.t2).await?);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        anyhow::Ok(())
    })
    .await??;
    assert_eq!(arrived, [SLOW, "never checked", "behind it"]);
    assert!(claimable(&f, &f.t2).await?.is_empty());
    f.env.cleanup().await
}
