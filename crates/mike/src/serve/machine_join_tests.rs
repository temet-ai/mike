use std::sync::atomic::{AtomicBool, Ordering};

use super::join_then;
use crate::store::persistence::PersistHandle;

fn lazy_handle() -> anyhow::Result<PersistHandle> {
    let pool =
        sqlx::postgres::PgPoolOptions::new().connect_lazy("postgres://nobody@127.0.0.1:1/none")?;
    Ok(PersistHandle::from_pools(
        crate::store::persistence::pool_classes::PoolClasses::single(pool),
    ))
}

#[tokio::test]
async fn serve_exits_when_join_fails() -> anyhow::Result<()> {
    let persist = lazy_handle()?;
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
        None,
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
