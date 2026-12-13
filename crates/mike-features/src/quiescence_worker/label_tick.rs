use std::sync::Arc;
use std::time::Duration;

use crate::config::steerer::SteererConfig;
use crate::llm::key::OpenRouterKeySlot;
use crate::llm::{LlmRole, LlmUsageSink, OpenRouterClient};
use crate::mike_state::InForce;
use crate::steerer::guard::label::{LabelPass, run_pass};
use crate::steerer::guard::label_prod::ProdAnswers;
use crate::steerer::prod_point;
use crate::steerer::reply_label::run_reply_label_pass;

use super::sweep::SweepContext;
use crate::session_jobs::Actor;
use crate::state::AppState;
use crate::store::persistence::{PersistError, scoped_work::inputs::Completion};

pub const LABEL_EVERY_TICKS: u64 = 5;

fn eval_client(ctx: &SweepContext<'_>) -> Option<OpenRouterClient> {
    labeller_client(ctx.config, ctx.settings, ctx.usage_sink, ctx.key_slot)
}

fn labeller_client(
    config: &SteererConfig,
    settings: &InForce,
    usage_sink: Option<&Arc<dyn LlmUsageSink>>,
    key_slot: &OpenRouterKeySlot,
) -> Option<OpenRouterClient> {
    let model = settings.settings().live_steerer_model(&config.model);
    let base = OpenRouterClient::new(
        String::new(),
        model,
        Some(config.openrouter_base_url.clone()),
        Some(Duration::from_secs(config.request_timeout_secs)),
    )
    .ok()?
    .with_attribution(LlmRole::Eval, usage_sink)
    .with_tier(crate::llm::provider::ModelTier::Strong);
    crate::llm::key::effective_client(&base, key_slot)
}

async fn run_guard_labels(ctx: &SweepContext<'_>, llm: &OpenRouterClient) {
    let report = run_pass(&LabelPass {
        persist: ctx.persist,
        llm,
        toggle_on: true,
        prod: ProdAnswers::new(ctx.decision_env(llm).decider(prod_point::POINT)),
    })
    .await;
    tracing::debug!(?report, "quiescence_worker: turn guard labeller pass");
}

async fn run_reply_labels(ctx: &SweepContext<'_>, llm: &OpenRouterClient) {
    let report = run_reply_label_pass(ctx.persist, llm).await;
    tracing::debug!(?report, "quiescence_worker: steering reply labeller pass");
}

pub(super) async fn process(state: AppState, actor: Actor) -> Result<Completion, PersistError> {
    let Some(db) = state.persist.as_ref() else {
        return Ok(Completion::Skip);
    };
    let records = super::Records::open(db).await;
    let config = state.config().steerer.clone();
    let ctx = SweepContext {
        persist: db,
        store: &state.store,
        steerer_registry: &state.steerer_registry,
        key_slot: &state.steerer_openrouter_key,
        config: &config,
        settings: &state.in_force,
        remote_control_streams: &state.remote_control_streams,
        injection_gate: &state.injection_gate,
        usage_sink: state.llm_usage_sink.as_ref(),
        embedding: &state.embedding_service,
        lessons: crate::state::lesson_hooks::hooks_in(&state.lesson_hooks),
        toggles: &state.in_force,
        records: &records,
    };
    if matches!(actor, Actor::Proposal) {
        ctx.lessons.proposer_tick(&ctx, 5, true).await;
    } else {
        let Some(llm) = eval_client(&ctx) else {
            return Ok(Completion::Wait("no_client", 300));
        };
        if matches!(actor, Actor::Guard) {
            run_guard_labels(&ctx, &llm).await;
        } else {
            run_reply_labels(&ctx, &llm).await;
        }
    }
    Ok(Completion::Empty)
}

#[cfg(test)]
mod tests {
    use arc_swap::ArcSwap;

    use super::*;
    use crate::settings::SettingsOverlay;

    fn empty_slot() -> OpenRouterKeySlot {
        Arc::new(ArcSwap::from_pointee(None))
    }

    fn settings_with_steerer_model(model: Option<&str>) -> InForce {
        InForce::new(
            crate::feature_toggles::FeatureToggles::default(),
            SettingsOverlay {
                steerer_model: model.map(str::to_owned),
                ..SettingsOverlay::default()
            },
        )
    }

    fn config_on(model: &str) -> SteererConfig {
        SteererConfig {
            model: model.to_owned(),
            ..SteererConfig::default()
        }
    }

    #[test]
    fn labeller_without_a_key_runs_on_a_codex_or_claude_steerer_model() {
        for model in ["codex/gpt-6-sol", "claude/opus"] {
            let client = labeller_client(
                &config_on("google/gemini-3.8-flash"),
                &settings_with_steerer_model(Some(model)),
                None,
                &empty_slot(),
            );
            assert_eq!(client.map(|c| c.model().to_owned()).as_deref(), Some(model));
        }
    }

    #[test]
    fn labeller_without_a_key_skips_an_openrouter_steerer_model() {
        let client = labeller_client(
            &config_on("google/gemini-3.8-flash"),
            &settings_with_steerer_model(None),
            None,
            &empty_slot(),
        );
        assert!(client.is_none());
    }

    #[test]
    fn labeller_follows_the_live_steerer_model_over_the_boot_model() {
        let live_wins = labeller_client(
            &config_on("google/gemini-3.8-flash"),
            &settings_with_steerer_model(Some("codex/gpt-6-sol")),
            None,
            &empty_slot(),
        );
        assert!(live_wins.is_some());
        let boot_ignored = labeller_client(
            &config_on("codex/gpt-6-sol"),
            &settings_with_steerer_model(Some("google/gemini-3.8-flash")),
            None,
            &empty_slot(),
        );
        assert!(boot_ignored.is_none());
    }

    #[test]
    fn labeller_runs_every_fifth_tick() {
        let tick = super::super::SWEEP_INTERVAL;
        let crate::worker_state::Cadence::Every(period) = super::super::records::LABELS.cadence
        else {
            panic!("labels must run periodically");
        };
        assert_eq!(period, tick * 5);
        let is_label_tick = |n: u32| n > 0 && (tick * n).as_secs().is_multiple_of(period.as_secs());
        assert!(!is_label_tick(0));
        assert!(!is_label_tick(4));
        assert!(is_label_tick(5));
        assert!(is_label_tick(10));
    }
}
