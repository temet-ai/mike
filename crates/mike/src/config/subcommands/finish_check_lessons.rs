use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};

use super::FinishCheckLessonsArgs;
use crate::analysis::embeddings::EmbeddingService;
use crate::config::{CliOverrides, ProxyConfig};
use crate::lesson_proposer::finish_checks::dry_run;
use crate::lesson_proposer::{ProposerDeps, ProposerSettings};
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::{LlmRole, OpenRouterClient};
use crate::semantic::SemanticConfig;
use crate::settings::SettingsOverlay;

fn lesson_client(
    config: &ProxyConfig,
    overlay: &SettingsOverlay,
    settings: &ProposerSettings,
) -> Result<OpenRouterClient> {
    let model = settings.effective_model.clone();
    let key = crate::llm::key::cli_api_key(
        config.steerer.openrouter_api_key.as_ref(),
        &overlay.llm_provider,
        None,
        &model,
    )
    .map_err(|e| anyhow::anyhow!("finish-check-lessons: {e}"))?;
    Ok(OpenRouterClient::new(
        key,
        model,
        Some(config.steerer.openrouter_base_url.clone()),
        Some(Duration::from_secs(config.steerer.request_timeout_secs)),
    )?
    .with_attribution(LlmRole::LessonProposer, None))
}

fn embedding_service(
    config: &ProxyConfig,
    rows: &[(String, serde_json::Value)],
) -> EmbeddingService {
    let embedding = EmbeddingService::new(&config.embedding);
    for (key, value) in rows.iter().filter(|(key, _)| {
        key.starts_with("embedding.") || key == crate::analysis::embeddings::ALLOW_REMOTE_SETTING
    }) {
        embedding.apply_setting(key, value);
    }
    embedding
}

pub(super) async fn finish_check_lessons(
    args: FinishCheckLessonsArgs,
    cli: CliOverrides,
) -> Result<()> {
    let mut config = crate::config::load::load(cli.clone())
        .context("failed to resolve config for finish-check-lessons")?;
    let persist = super::eval::connect(cli, false).await?;
    let rows = persist.fetch_settings().await?;
    crate::config::apply_settings_overrides(&mut config, &rows);
    let embedding = embedding_service(&config, &rows);
    let semantic = SemanticConfig::from_rows(&rows);
    let overlay = Arc::new(crate::settings::apply_db_rows_to_overlay(rows));
    let settings = ProposerSettings::load(&persist).await;
    let llm = lesson_client(&config, &overlay, &settings)?;
    let toggles =
        crate::mike_state::in_force::toggles_from_rows(persist.fetch_feature_toggles().await?);
    let decisions = DecisionEnv::new(llm.clone(), persist.clone(), toggles.decisions, overlay);
    let run = dry_run::run(
        &ProposerDeps {
            persist: &persist,
            llm: &llm,
            embedding: &embedding,
            semantic: &semantic,
            settings: &settings,
            decisions: Some(&decisions),
        },
        args.limit,
    )
    .await?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&run)?);
    } else {
        print!("{}", run.render(args.texts));
    }
    Ok(())
}
