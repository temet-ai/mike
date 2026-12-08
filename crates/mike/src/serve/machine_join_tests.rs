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
