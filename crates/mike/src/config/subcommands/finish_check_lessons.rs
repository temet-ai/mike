use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};

use super::FinishCheckLessonsArgs;
use crate::analysis::embeddings::EmbeddingService;
use crate::config::{CliOverrides, ProxyConfig};
use crate::lesson_proposer::finish_checks::dry_run;
use crate::lesson_proposer::{ProposerDeps, ProposerSettings};
use crate::llm::budget::{RoleSharePcts, RoleShares};
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::limiter::{CallLimiter, LimiterLimits};
use crate::llm::{LlmRole, OpenRouterClient};
use crate::semantic::SemanticConfig;
use crate::settings::SettingsOverlay;

const CALLS_PER_MINUTE: u32 = 60;
const CALLS_PER_FIND: u32 = 3;

fn limiter_for_this_run(finds: i64) -> Arc<CallLimiter> {
    let calls = u32::try_from(finds)
        .unwrap_or_default()
        .saturating_mul(CALLS_PER_FIND);
    Arc::new(CallLimiter::with_limits(LimiterLimits {
        shares: RoleShares::from_pcts(RoleSharePcts {
            lesson_proposer: 100,
            ..RoleSharePcts::default()
        }),
        ..LimiterLimits::fixed(
            CALLS_PER_MINUTE,
            Duration::from_secs(60),
            calls,
            Duration::from_secs(86_400),
        )
    }))
}

fn lesson_client(
    config: &ProxyConfig,
    overlay: &SettingsOverlay,
    settings: &ProposerSettings,
    finds: i64,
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
    .with_limiter(limiter_for_this_run(finds))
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

fn new_file(path: &Path) -> Result<File> {
    File::create_new(path)
        .with_context(|| format!("finish-check-lessons: cannot make {}", path.display()))
}

fn discard(made: Option<&Path>) {
    if let Some(path) = made
        && let Err(error) = std::fs::remove_file(path)
    {
        eprintln!("The empty {} is still there: {error}", path.display());
    }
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
    let llm = lesson_client(&config, &overlay, &settings, args.limit)?;
    let toggles =
        crate::mike_state::in_force::toggles_from_rows(persist.fetch_feature_toggles().await?);
    let decisions = DecisionEnv::new(llm.clone(), persist.clone(), toggles.decisions, overlay);
    eprintln!(
        "Reading up to {} finds with {}. The result is printed at the end.",
        args.limit,
        llm.model()
    );
    let sessions = args.sessions.as_deref().map(new_file).transpose()?;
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
    .await
    .inspect_err(|_| discard(args.sessions.as_deref()))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&run)?);
    } else {
        print!("{}", run.render(args.texts));
    }
    if let Some(mut file) = sessions {
        file.write_all(run.sources_csv().as_bytes())
            .context("finish-check-lessons: cannot write the sessions")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{CALLS_PER_FIND, CALLS_PER_MINUTE, limiter_for_this_run, new_file};
    use crate::llm::LlmRole;

    #[test]
    fn limiter_for_this_run_leaves_every_call_of_the_minute_to_the_proposer() {
        let budget = limiter_for_this_run(200).available(LlmRole::LessonProposer);
        assert_eq!(budget.calls_now, CALLS_PER_MINUTE);
        assert_eq!(budget.window_remaining_calls, 200 * CALLS_PER_FIND);
    }

    #[test]
    fn limiter_for_this_run_of_few_finds_stops_at_their_calls() {
        let budget = limiter_for_this_run(2).available(LlmRole::LessonProposer);
        assert_eq!(budget.calls_now, 2 * CALLS_PER_FIND);
    }
    #[test]
    fn new_file_never_takes_the_place_of_one_that_exists() -> anyhow::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("sessions.csv");
        new_file(&path)?;
        let refused = new_file(&path).err().map(|error| error.to_string());
        assert!(refused.is_some_and(|text| text.contains("sessions.csv")));
        Ok(())
    }
}
