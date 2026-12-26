use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{BuilderLoop, DossierWorkerDeps, Hourly};
use crate::config::ProxyConfig;
use crate::dossier::ask_again_fixture::Fixture;
use crate::feature_toggles::FeatureToggles;
use crate::llm::decisions::typed_stub;
use crate::mike_state::InForce;
use crate::settings::SettingsOverlay;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::test_support::seed_machine;

const PROBE: &str = "Reply with only the names of the failing tests";

async fn worker(
    f: &Fixture,
    persist: PersistHandle,
    dossier_builder: bool,
) -> anyhow::Result<BuilderLoop> {
    let toggles = InForce::new(
        FeatureToggles {
            decisions: true,
            dossier_builder,
            ..FeatureToggles::default()
        },
        typed_stub::overlay(&f.server.uri()),
    );
    let config = ProxyConfig::for_tests_in_memory();
    let mut base = AppState::new(config).await?.base;
    base.persist = Some(persist.clone());
    base.in_force = toggles.clone();
    let mut worker = BuilderLoop::start(DossierWorkerDeps {
        base: Some(base),
        persist,
        toggles,
        shutdown: CancellationToken::new(),
    })
    .await;
    worker.asking_again = Hourly::first_at(Instant::now());
    Ok(worker)
}

async fn undecided_probes(f: &Fixture, count: i64) -> anyhow::Result<Vec<i64>> {
    let mut sessions = Vec::new();
    for _ in 0..count {
        let session = f.session(None).await?;
        f.prompt(session, 0, PROBE).await?;
        sessions.push(session);
    }
    f.build(&sessions, None).await?;
    Ok(sessions)
}

#[tokio::test]
async fn the_builder_asks_again_when_its_hour_is_up() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    let probe = undecided_probes(&f, 1).await?[0];
    let stage = f.session(Some("temet_work")).await?;
    f.prompt(stage, 0, "Review the pull request.").await?;
    let words = "why are you as a reviewer rerunning the tests";
    let request = f.prompt(stage, 1, words).await?;
    f.persist
        .dossier()
        .record_interjection(request, words)
        .await?;
    f.comes_back();

    let mut switched_off = worker(&f, f.persist.clone(), false).await?;
    switched_off.asking_again = Hourly::first_at(switched_off.backstop_at);
    switched_off.run_due().await;
    assert_eq!(f.kinds_of_interjections().await?, vec![None], "not due yet");
    switched_off.asking_again = Hourly::first_at(Instant::now());
    switched_off.run_due().await;
    let filled = vec![Some("stage_correction".to_owned())];
    assert_eq!(f.kinds_of_interjections().await?, filled);
    assert_eq!(f.kind(probe).await?.1, "probe", "the builder is off");

    let mut builder = worker(&f, f.persist.clone(), true).await?;
    builder.run_due().await;
    assert_eq!(f.kind(probe).await?.1, "probe_rejected");
    assert!(builder.next_deadline() > Instant::now());

    builder.deps.base = None;
    builder.deps.toggles = InForce::new(FeatureToggles::default(), SettingsOverlay::default());
    builder.asking_again = Hourly::first_at(Instant::now());
    builder.run_due().await;
    assert_eq!(
        builder.asking_record.last_skip().as_deref(),
        Some("toggle_off")
    );
    f.cleanup().await
}

#[tokio::test]
async fn the_pass_builds_one_session_and_stops_when_nobody_answers() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    let sessions = undecided_probes(&f, 4).await?;
    let built = "SELECT count(*) FROM memory.turn_facts WHERE built_at > $1";
    let before = chrono::Utc::now();
    let mut builder = worker(&f, f.persist.clone(), true).await?;
    builder.run_due().await;
    let rebuilt: i64 = sqlx::query_scalar(built)
        .bind(before)
        .fetch_one(f.persist.pool())
        .await?;
    assert_eq!((rebuilt, f.calls().await), (1, 1));

    f.comes_back();
    builder.asking_again = Hourly::first_at(Instant::now());
    builder.run_due().await;
    for session in sessions {
        assert_eq!(f.kind(session).await?.1, "probe_rejected");
    }
    f.cleanup().await
}

async fn two_machines(f: &Fixture) -> anyhow::Result<Vec<BuilderLoop>> {
    let mut machines = Vec::new();
    for _ in 0..2 {
        let machine = seed_machine(f.persist.pool(), Uuid::new_v4()).await?;
        machines.push(worker(f, f.persist.clone().as_machine(machine), true).await?);
    }
    Ok(machines)
}

#[tokio::test]
async fn one_machine_at_a_time_asks_again() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    let probe = undecided_probes(&f, 1).await?[0];
    let mut machines = two_machines(&f).await?;
    f.comes_back();
    machines[0].run_due().await;
    assert_eq!(f.kind(probe).await?.1, "probe_rejected");
    let asked = f.calls().await;
    machines[1].run_due().await;
    assert_eq!(f.calls().await, asked, "the other machine holds the role");
    assert_eq!(
        machines[1].asking_record.last_skip().as_deref(),
        Some("lease_held_elsewhere")
    );
    f.cleanup().await
}

#[tokio::test]
async fn a_machine_that_cannot_reach_the_model_lets_another_one_ask() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    let probe = undecided_probes(&f, 1).await?[0];
    let mut machines = two_machines(&f).await?;
    machines[0].run_due().await;
    assert_eq!(f.calls().await, 1);
    f.comes_back();
    machines[1].run_due().await;
    assert_eq!(f.kind(probe).await?.1, "probe_rejected");
    machines[0].asking_again = Hourly::first_at(Instant::now());
    machines[0].run_due().await;
    assert_eq!(
        machines[0].asking_record.last_skip().as_deref(),
        Some("lease_held_elsewhere"),
        "the one that reaches it keeps the role"
    );
    f.cleanup().await
}
