use std::sync::Arc;

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{BuilderLoop, DossierWorkerDeps};
use crate::config::ProxyConfig;
use crate::dossier::ask_again::tests::Fixture;
use crate::feature_toggles::FeatureToggles;
use crate::mike_state::InForce;
use crate::settings::SettingsOverlay;
use crate::state::AppState;
use crate::store::persistence::dossier_repo::DossierPersist as _;

async fn worker(f: &Fixture, dossier_builder: bool) -> anyhow::Result<BuilderLoop> {
    let toggles = InForce::new(
        FeatureToggles {
            decisions: true,
            dossier_builder,
            ..FeatureToggles::default()
        },
        SettingsOverlay::default(),
    );
    let mut config = ProxyConfig::for_tests_in_memory();
    config.set_openrouter_base_url(f.server.uri());
    let mut base = AppState::new(config).await?.base;
    base.persist = Some(f.persist.clone());
    base.in_force = toggles.clone();
    base.steerer_openrouter_key
        .store(Arc::new(Some("sk-test".to_owned().into())));
    let deps = DossierWorkerDeps {
        base: Some(base),
        persist: f.persist.clone(),
        toggles,
        shutdown: CancellationToken::new(),
    };
    Ok(BuilderLoop::start(deps).await)
}

#[tokio::test]
async fn the_builder_asks_again_when_its_hour_is_up() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    let probe = f.session(None).await?;
    f.prompt(probe, 0, "Reply with only the names of the failing tests")
        .await?;
    f.build(&[probe], None).await?;
    let stage = f.session(Some("temet_work")).await?;
    f.prompt(stage, 0, "Review the pull request.").await?;
    let words = "why are you as a reviewer rerunning the tests";
    let request = f.prompt(stage, 1, words).await?;
    f.persist
        .dossier()
        .record_interjection(request, words)
        .await?;
    f.comes_back();

    let filled = vec![Some("stage_correction".to_owned())];
    let mut switched_off = worker(&f, false).await?;
    switched_off.run_due().await;
    assert_eq!(f.kinds_of_interjections().await?, vec![None], "not due yet");
    switched_off.asking_again = super::Hourly::first_at(Instant::now());
    switched_off.run_due().await;
    assert_eq!(f.kinds_of_interjections().await?, filled);
    assert_eq!(f.kind(probe).await?.1, "probe", "the builder is off");

    let mut builder = worker(&f, true).await?;
    builder.asking_again = super::Hourly::first_at(Instant::now());
    builder.run_due().await;
    assert_eq!(f.kind(probe).await?.1, "probe_rejected");
    assert!(builder.next_deadline() > Instant::now());
    f.cleanup().await
}
