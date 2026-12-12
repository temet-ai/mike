use super::*;

fn key(session: Uuid) -> Key {
    Key {
        session,
        project: 1,
        context: 1,
        input: "input".to_owned(),
    }
}

fn result() -> Completed {
    Completed {
        catalog: vec!["deploying".to_owned()],
        generation: 1,
        mappings: vec![Mapping {
            typed: "deploy".to_owned(),
            mapped: "deploying".to_owned(),
            probability: 0.9,
        }],
    }
}

#[tokio::test]
async fn pending_mapping_returns_immediately_coalesces_and_becomes_ready() -> anyhow::Result<()> {
    let cache = Arc::new(Cache::default());
    let key = key(Uuid::new_v4());
    let now = Instant::now();
    let Lookup::Start(work) = cache.lookup(key.clone(), Some((1, vec![1])), now) else {
        anyhow::bail!("mapping did not start");
    };
    assert_eq!(cache.pending_count(), 1);
    let (release, waiting) = tokio::sync::oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        waiting.await?;
        work.complete(result());
        anyhow::Ok(())
    });
    for _ in 0..20 {
        assert!(matches!(
            cache.lookup(key.clone(), Some((1, vec![1])), now),
            Lookup::Pending
        ));
    }
    release
        .send(())
        .map_err(|_| anyhow::anyhow!("worker ended"))?;
    task.await??;
    assert_eq!(cache.pending_count(), 0);
    let Lookup::Ready(mappings) = cache.lookup(key, Some((1, vec![1])), now) else {
        anyhow::bail!("completed mapping not consumed");
    };
    assert_eq!(mappings, result().mappings);
    Ok(())
}

#[tokio::test]
async fn changed_catalog_context_and_session_do_not_consume_old_mapping() -> anyhow::Result<()> {
    let cache = Arc::new(Cache::default());
    let key = key(Uuid::new_v4());
    let now = Instant::now();
    let Lookup::Start(work) = cache.lookup(key.clone(), Some((1, vec![1])), now) else {
        anyhow::bail!("mapping did not start");
    };
    work.complete(result());
    let Lookup::Start(changed) = cache.lookup(key.clone(), Some((1, vec![2])), now) else {
        anyhow::bail!("catalog change reused an unchecked mapping");
    };
    assert!(changed.previous.is_some());
    let mut other = key.clone();
    other.context += 1;
    assert!(matches!(
        cache.lookup(other, Some((1, vec![1])), now),
        Lookup::Start(_)
    ));
    let other = Key {
        session: Uuid::new_v4(),
        ..key
    };
    assert!(matches!(
        cache.lookup(other, Some((1, vec![1])), now),
        Lookup::Start(_)
    ));
    Ok(())
}

#[tokio::test]
async fn old_catalog_completion_does_not_claim_new_version() -> anyhow::Result<()> {
    let cache = Arc::new(Cache::default());
    let key = key(Uuid::new_v4());
    let now = Instant::now();
    let Lookup::Start(work) = cache.lookup(key.clone(), Some((1, vec![1])), now) else {
        anyhow::bail!("mapping did not start");
    };
    assert!(matches!(
        cache.lookup(key.clone(), Some((1, vec![2])), now),
        Lookup::Pending
    ));
    work.complete(result());
    assert!(matches!(
        cache.lookup(key, Some((1, vec![2])), now),
        Lookup::Start(_)
    ));
    Ok(())
}

#[tokio::test]
async fn inflight_work_and_retained_results_have_fixed_bounds() -> anyhow::Result<()> {
    let cache = Arc::new(Cache::default());
    let now = Instant::now();
    let mut pending = Vec::new();
    for _ in 0..MAX_PENDING {
        let Lookup::Start(work) = cache.lookup(key(Uuid::new_v4()), None, now) else {
            anyhow::bail!("capacity was exhausted early");
        };
        pending.push(work);
    }
    assert!(matches!(
        cache.lookup(key(Uuid::new_v4()), None, now),
        Lookup::Pending
    ));
    for work in pending {
        work.complete(result());
    }
    for _ in 0..CAPACITY * 10 {
        let Lookup::Start(work) = cache.lookup(key(Uuid::new_v4()), None, now) else {
            anyhow::bail!("completed work held an execution slot");
        };
        work.complete(result());
    }
    assert_eq!(
        cache
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entries
            .len(),
        CAPACITY
    );
    Ok(())
}
