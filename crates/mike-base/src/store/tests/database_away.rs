use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::RwLock;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::Instant;

use super::{make_test_request, small_policy};
use crate::store::RequestStore;
use crate::store::models::{InterceptedRequest, RequestId};
use crate::store::persistence::pool_classes::PoolClasses;
use crate::store::persistence::test_support::{TEST_HOST_MACHINE, TestDb};
use crate::store::persistence::{HeldPolicy, PersistError, PersistHandle, Recorded, capture_retry};
use crate::store::request_completion::NonStreamingCompletion;

const ONE_WAIT: Duration = Duration::from_secs(5);

type Store = Arc<RwLock<RequestStore>>;

fn handle_at(database_url: &str, wait: Duration) -> anyhow::Result<PersistHandle> {
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(wait)
        .connect_lazy(database_url)?;
    let handle = PersistHandle::from_pools(PoolClasses::single(pool));
    handle.set_host_machine(TEST_HOST_MACHINE);
    Ok(handle)
}

fn store_on(handle: &PersistHandle) -> Store {
    let mut store = RequestStore::new(small_policy(100));
    store.set_persist(handle.clone());
    Arc::new(RwLock::new(store))
}

fn gone_store() -> anyhow::Result<Store> {
    let handle = handle_at("postgres://nobody@127.0.0.1:1/gone", ONE_WAIT)?;
    Ok(store_on(&handle))
}

async fn arrive(store: &Store) -> InterceptedRequest {
    let session = uuid::Uuid::new_v4().to_string();
    let mut req = make_test_request(None, &session);
    RequestStore::capture_request_stub(store, &mut req, true).await;
    req
}

async fn time_of<T>(work: impl Future<Output = T>) -> (Duration, T) {
    let started = Instant::now();
    let done = work.await;
    (started.elapsed(), done)
}

#[tokio::test(start_paused = true)]
async fn arrival_database_gone_only_the_first_request_waits_for_it() -> anyhow::Result<()> {
    let store = gone_store()?;

    let (first, _) = time_of(arrive(&store)).await;
    let (later, _) = time_of(arrive(&store)).await;
    let (eight_at_once, _) =
        time_of(futures::future::join_all((0..8).map(|_| arrive(&store)))).await;

    assert_eq!(
        [first, later, eight_at_once].map(|waited| waited.as_secs()),
        [5, 0, 0],
        "seconds the first, a later and eight concurrent requests were held up"
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn arrival_database_goes_away_requests_already_waiting_share_one_wait() -> anyhow::Result<()>
{
    let store = gone_store()?;

    let (waited, _) = time_of(futures::future::join_all((0..8).map(|_| arrive(&store)))).await;

    assert_eq!(waited.as_secs(), 5);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn buffered_answer_database_known_gone_is_kept_without_a_wait() -> anyhow::Result<()> {
    let store = gone_store()?;
    arrive(&store).await;
    let mut req = make_test_request(None, &uuid::Uuid::new_v4().to_string());
    let request_id = RequestId::from_raw(41);
    req.id = request_id;
    store.write().await.insert(req);
    assert!(!capture_retry::is_deferred(request_id));

    let (waited, ()) = time_of(RequestStore::complete_non_streaming(
        &store,
        NonStreamingCompletion {
            request_id,
            response_status: 200,
            response_headers: Vec::new(),
            response_body: bytes::Bytes::from_static(br#"{"content":[]}"#),
            response_text: String::new(),
            upstream_request_id: None,
        },
    ))
    .await;

    assert_eq!(waited.as_secs(), 0);
    assert!(capture_retry::is_deferred(request_id));
    Ok(())
}

#[tokio::test]
async fn late_write_database_back_before_it_is_noticed_is_recorded() -> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = test_db.acquire_shared().await?;
    let handle = db.persist().await?;
    let mut req = make_test_request(None, &uuid::Uuid::new_v4().to_string());
    req.id = RequestId::fallback();
    req.completed_at = Some(chrono::Utc::now());
    let no_answer = PersistError::Database(sqlx::Error::PoolTimedOut);
    assert!(
        handle
            .unless_away(async { Err::<(), _>(no_answer) })
            .await
            .is_err()
    );
    assert!(handle.unless_away(async { Ok(()) }).await.is_err());

    let recorded = handle.record_request(&req, HeldPolicy::WriteNow).await?;

    assert!(matches!(recorded, Recorded::Written(_)));
    Ok(())
}

#[tokio::test]
async fn late_request_id_ids_are_at_hand_is_lower_than_those_of_later_arrivals()
-> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = test_db.acquire_shared().await?;
    let handle = db.persist().await?;
    let before = handle.reserve_request_id().await?;

    let late = handle.reserve_late_request_id().await?;

    let after = handle.reserve_request_id().await?;
    assert!(before < late && late < after, "{before} {late} {after}");
    Ok(())
}

struct Relay {
    port: u16,
    target: String,
    serving: JoinHandle<()>,
}

impl Relay {
    async fn before(database_url: &str) -> anyhow::Result<(Self, String)> {
        let options = PgConnectOptions::from_str(database_url)?;
        let target = format!("{}:{}", options.get_host(), options.get_port());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let relayed = database_url.replace(&target, &format!("127.0.0.1:{port}"));
        let serving = tokio::spawn(relay(listener, target.clone()));
        let relay = Self {
            port,
            target,
            serving,
        };
        Ok((relay, relayed))
    }

    async fn cut(&mut self) {
        self.serving.abort();
        let _ = (&mut self.serving).await;
    }

    async fn restore(&mut self) -> anyhow::Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", self.port)).await?;
        self.serving = tokio::spawn(relay(listener, self.target.clone()));
        Ok(())
    }
}

async fn relay(listener: TcpListener, target: String) {
    let mut open = JoinSet::new();
    while let Ok((mut client, _)) = listener.accept().await {
        let target = target.clone();
        open.spawn(async move {
            if let Ok(mut server) = TcpStream::connect(target).await {
                let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
            }
        });
    }
}

#[tokio::test]
async fn arrival_database_back_requests_are_numbered_again() -> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = test_db.acquire_shared().await?;
    let (mut relay, relayed) = Relay::before(&db.database_url).await?;
    let handle = handle_at(&relayed, Duration::from_millis(500))?;
    let store = store_on(&handle);
    assert_eq!(arrive(&store).await.request_number, Some(1));

    relay.cut().await;
    let during = arrive(&store).await;
    assert_eq!(during.request_number, None);

    relay.restore().await?;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if arrive(&store).await.request_number.is_some() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await?;

    relay.cut().await;
    Ok(())
}
