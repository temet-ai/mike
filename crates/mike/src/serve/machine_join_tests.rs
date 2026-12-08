use std::sync::atomic::{AtomicBool, Ordering};

use super::join_then;

#[derive(Clone)]
struct FakeDatabase;

#[tokio::test]
async fn serve_exits_when_join_fails() -> anyhow::Result<()> {
    let persist = FakeDatabase;
    let booted = AtomicBool::new(false);
    let outcome = join_then(
        Some(&persist),
        |_| async { Err(anyhow::anyhow!("the database refused the machine row")) },
        || async {
            booted.store(true, Ordering::SeqCst);
            Ok(())
        },
    )
    .await;
    let Err(error) = outcome else {
        anyhow::bail!("a failed join let the boot continue");
    };
    assert!(format!("{error:#}").contains("the database refused the machine row"));
    assert!(!booted.load(Ordering::SeqCst));
    Ok(())
}

#[tokio::test]
async fn serve_without_persistence_starts_without_join() -> anyhow::Result<()> {
    let joined = AtomicBool::new(false);
    let booted = AtomicBool::new(false);
    join_then(
        None::<&FakeDatabase>,
        |_| async {
            joined.store(true, Ordering::SeqCst);
            Ok(())
        },
        || async {
            booted.store(true, Ordering::SeqCst);
            Ok(())
        },
    )
    .await?;
    assert!(!joined.load(Ordering::SeqCst));
    assert!(booted.load(Ordering::SeqCst));
    Ok(())
}

struct FakeHost(Option<uuid::Uuid>);

impl super::JoinedHost for FakeHost {
    fn joined_machine(&self) -> Option<uuid::Uuid> {
        self.0
    }
}

#[test]
fn require_joined_machine_refuses_empty_handle() {
    let refused = super::require_joined_machine(&FakeHost(None));
    let Err(error) = refused else {
        panic!("a handle with no joined machine was accepted");
    };
    assert!(format!("{error:#}").contains("no joined machine"));
    let machine = uuid::Uuid::new_v4();
    assert_eq!(
        super::require_joined_machine(&FakeHost(Some(machine))).ok(),
        Some(machine)
    );
}

#[tokio::test]
async fn serve_stops_before_binding_without_machine() -> anyhow::Result<()> {
    let probe = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = probe.local_addr()?;
    drop(probe);
    let bound = AtomicBool::new(false);
    let outcome = super::bind_when_joined(Some(&FakeHost(None)), || async {
        bound.store(true, Ordering::SeqCst);
        Ok(tokio::net::TcpListener::bind(addr).await?)
    })
    .await;
    assert!(outcome.is_err(), "serving went on without a joined machine");
    assert!(!bound.load(Ordering::SeqCst), "the listener was bound");
    let free = tokio::net::TcpListener::bind(addr).await;
    assert!(
        free.is_ok(),
        "the proxy port was taken although serving stopped"
    );
    Ok(())
}
