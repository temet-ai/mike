use std::ffi::OsStr;
use std::path::PathBuf;
use std::time::Duration;

use super::observed::{
    CodexFacts, FeatureFacts, ModelFacts, PromptAssistantFacts, WorkerProviderFacts,
};
use crate::config::ProxyConfig;
use crate::host::Host;
use crate::launch::cli::locate_executable;
use crate::store::persistence::PersistHandle;
use crate::tui::tcp_reachable;

const PROMPT_ASSISTANT_KEY: &str = "prompt_assistant";
const PROMPT_ASSISTANT_PORT: &str = "9985";
const TOGGLE_TIMEOUT: Duration = Duration::from_secs(3);

pub(super) async fn observe(
    config: &ProxyConfig,
    models: &ModelFacts,
    host: &dyn Host,
) -> FeatureFacts {
    FeatureFacts {
        jobs: host.scheduled_jobs(),
        worker_provider: worker_provider(models),
        codex: codex(models),
        prompt_assistant: prompt_assistant(toggle_enabled(config, PROMPT_ASSISTANT_KEY).await)
            .await,
    }
}

fn worker_provider(models: &ModelFacts) -> WorkerProviderFacts {
    let claude_on_service_path =
        crate::service::ServiceInputs::from_process()
            .ok()
            .and_then(|inputs| {
                let path = crate::service::service_path(&inputs);
                locate_executable(&crate::claude::claude_binary(), Some(OsStr::new(&path)))
            });
    WorkerProviderFacts {
        claude_on_service_path,
        openrouter_key_variable: models.openrouter_key_variable.clone(),
    }
}

fn codex(models: &ModelFacts) -> CodexFacts {
    CodexFacts {
        on_path: models.codex_on_path,
        routed: codex_config().is_some_and(|config| routes_codex(&config)),
    }
}

fn codex_config() -> Option<String> {
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".codex")))?;
    std::fs::read_to_string(home.join("config.toml")).ok()
}

pub(super) fn routes_codex(config: &str) -> bool {
    let base_url = config
        .parse::<toml::Table>()
        .ok()
        .and_then(|table| reqwest::Url::parse(table.get("openai_base_url")?.as_str()?).ok());
    base_url.is_some_and(|url| {
        matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
            && (url.path() == "/codex" || url.path().starts_with("/codex/"))
    })
}

async fn toggle_enabled(config: &ProxyConfig, key: &str) -> bool {
    let default = crate::feature_toggles::get_toggle_enabled(
        &crate::feature_toggles::FeatureToggles::default(),
        key,
    )
    .unwrap_or(false);
    let Some(url) = config
        .database_url
        .as_deref()
        .filter(|url| config.persist_enabled && !url.trim().is_empty())
    else {
        return default;
    };
    let read = async {
        let persist = PersistHandle::connect_read_only(url).await.ok()?;
        let rows = persist.fetch_feature_toggles().await.ok();
        persist.pool().close().await;
        rows
    };
    let rows = tokio::time::timeout(TOGGLE_TIMEOUT, read)
        .await
        .ok()
        .flatten();
    rows.and_then(|rows| {
        rows.into_iter()
            .find(|(name, _, _)| name == key)
            .map(|(_, enabled, _)| enabled)
    })
    .unwrap_or(default)
}

async fn prompt_assistant(enabled: bool) -> PromptAssistantFacts {
    let port = std::env::var("PROMPT_ASSISTANT_PORT")
        .ok()
        .filter(|port| port.parse::<u16>().is_ok())
        .unwrap_or_else(|| PROMPT_ASSISTANT_PORT.to_owned());
    let addr = format!("127.0.0.1:{port}");
    let answering = enabled && tcp_reachable(&addr).await;
    PromptAssistantFacts {
        enabled,
        addr,
        answering,
    }
}
