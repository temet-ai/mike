use serde_json::json;
use tokio::net::TcpSocket;

use super::support::{Machine, World};
use crate::analysis::{EmbeddingConfig, EmbeddingService};
use crate::machine_state::{Capability, CapabilityRow};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::project_work::Ready;
use crate::worker_state::Skip;

fn cut_off(machine: &mut Machine) -> anyhow::Result<TcpSocket> {
    let refuses_connections = TcpSocket::new_v4()?;
    refuses_connections.bind(([127, 0, 0, 1], 0).into())?;
    let url = format!("http://{}", refuses_connections.local_addr()?);
    machine.worker.embedding = EmbeddingService::new(&EmbeddingConfig {
        enabled: true,
        url,
        model: "test-model".to_owned(),
        ..Default::default()
    });
    Ok(refuses_connections)
}

async fn stands_back(machine: &Machine) -> bool {
    machine
        .worker
        .claim(machine.executor, 2)
        .await
        .is_err_and(|refusal| {
            refusal.skip == Skip::CannotServe
                && refusal
                    .detail
                    .is_some_and(|detail| detail.contains("no connection"))
        })
}

async fn probe_passes(machine: &Machine) -> anyhow::Result<()> {
    let reached = CapabilityRow::new(Capability::EmbedderEndpoint, true, None);
    Ok(machine.persist.record_capabilities(&[reached]).await?)
}

#[tokio::test]
async fn machine_that_cannot_reach_the_embedder_leaves_the_project_to_one_that_can()
-> anyhow::Result<()> {
    let mut world = World::new(2, 50).await?;
    let _refuses_connections = cut_off(&mut world.machines[0])?;
    let project = world.project("/src/cut-off").await?;
    let lesson = world
        .lesson(project, "promoted by the healthy one", 20)
        .await?;
    let [broken, healthy] = &world.machines[..] else {
        anyhow::bail!("two machines");
    };

    let claimed = broken.claim().await?;
    assert_eq!(claimed.len(), 1);
    assert!(healthy.round().await?.is_empty(), "held by the other");
    let after_idle = Ready::AfterIdle(chrono::Duration::minutes(5));
    let looks_again = healthy
        .persist
        .lessons()
        .next_project_due(after_idle)
        .await?
        .ok_or_else(|| anyhow::anyhow!("a held project is looked at again"))?;
    assert!(
        looks_again - chrono::Utc::now() < chrono::Duration::seconds(35),
        "not only when the claim ends"
    );

    for job in claimed {
        assert!(broken.worker.perform(job).await.is_err());
    }
    let work = world.work(project).await?;
    assert!(work.due_in_secs <= 0.0, "due in {}", work.due_in_secs);
    assert_eq!((work.attempts, work.waits, work.held), (0, 0, false));
    assert_eq!(work.unanswered, json!([]));
    assert!(work.last_error.is_some());
    assert!(stands_back(broken).await);

    healthy.persist.lessons().forget_idle_projects();
    assert_eq!(healthy.round().await?, [Ok(true)]);
    assert_eq!(world.promotions(lesson).await?, 1);

    let next = world
        .lesson(project, "after the connection is back", 20)
        .await?;
    assert!(stands_back(broken).await, "no probe has passed yet");
    let mut world = world;
    world.machines[0].worker.embedding = world.embedder.service();
    assert!(stands_back(&world.machines[0]).await);
    probe_passes(&world.machines[0]).await?;
    assert_eq!(world.machines[0].round().await?, [Ok(true)]);
    assert_eq!(world.promotions(next).await?, 1);
    world.finish().await
}

#[tokio::test]
async fn embedder_no_machine_can_reach_costs_each_one_attempt() -> anyhow::Result<()> {
    let mut world = World::new(3, 50).await?;
    let _refuse_connections = world
        .machines
        .iter_mut()
        .map(cut_off)
        .collect::<anyhow::Result<Vec<_>>>()?;
    let project = world.project("/src/all-cut-off").await?;
    let lesson = world.lesson(project, "waits for a probe", 20).await?;
    for machine in &world.machines {
        let outcomes = machine.round().await?;
        assert!(outcomes.len() == 1 && outcomes[0].is_err(), "{outcomes:?}");
    }
    for machine in &world.machines {
        assert!(stands_back(machine).await);
    }
    let work = world.work(project).await?;
    assert_eq!((work.attempts, work.waits, work.held), (0, 0, false));
    assert_eq!(world.stage(lesson).await?, "raw");

    for machine in &mut world.machines {
        machine.worker.embedding = world.embedder.service();
        probe_passes(machine).await?;
    }
    assert_eq!(world.machines[2].round().await?, [Ok(true)]);
    assert!(world.machines[0].round().await?.is_empty());
    assert_eq!(world.promotions(lesson).await?, 1);
    world.finish().await
}
