use chrono::Utc;
use uuid::Uuid;

use super::*;
use crate::machine_state::{Capabilities, Capability, CapabilityState};

fn caps(rows: &[(Capability, bool)]) -> Capabilities {
    let now = Utc::now();
    Capabilities::from_rows(rows.iter().map(|(capability, ok)| {
        (
            capability.as_str().to_owned(),
            CapabilityState {
                ok: *ok,
                detail: Some("probe".to_owned()),
                checked_at: now,
                since: now,
            },
        )
    }))
}

fn knows_all(extra: &[(Capability, bool)]) -> Capabilities {
    let mut rows: Vec<(Capability, bool)> = Provider::ALL
        .into_iter()
        .map(|provider| (Capability::Provider(provider), true))
        .collect();
    rows.extend_from_slice(extra);
    caps(&rows)
}

fn machine(name: &str, up: bool, capabilities: Capabilities) -> MachineNow {
    MachineNow {
        machine_uuid: Uuid::new_v4(),
        name: name.to_owned(),
        name_source: "host".to_owned(),
        host_name: Some(name.to_owned()),
        version: 1,
        boot_id: Some(1),
        build_sha: Some("abc123def456".to_owned()),
        build_version: None,
        started_at: None,
        heartbeat_at: None,
        heartbeat_age_secs: None,
        up,
        up_basis: if up { "heartbeat" } else { "down" }.to_owned(),
        caps_known: capabilities.known(),
        capabilities: sqlx::types::Json(capabilities),
        roles: Vec::new(),
        sidecar_version: None,
        sidecar_seen_at: None,
        sidecar_up: false,
        build_committed_at: None,
        behind: false,
        newest_build_sha: None,
    }
}

fn model(value: &str) -> serde_json::Value {
    serde_json::json!(value)
}

#[test]
fn provider_unknown_to_an_up_build_is_refused_and_names_it() -> anyhow::Result<()> {
    let old = caps(&[
        (Capability::Provider(Provider::OpenRouter), true),
        (Capability::OpenRouterKey, true),
    ]);
    let machines = [
        machine("omit", true, knows_all(&[(Capability::AgyCli, true)])),
        machine("infra", true, old),
    ];
    let Err(refusal) = check(
        "judge_worker.model",
        &model("agy/gemini-low"),
        &ProviderPolicy::default(),
        &machines,
    ) else {
        anyhow::bail!("an up build that does not know agy refuses the write");
    };
    assert_eq!(refusal.machines, ["infra"]);
    assert!(
        refusal.reason.starts_with("infra runs a build"),
        "{}",
        refusal.reason
    );
    assert!(refusal.reason.contains("agy"), "{}", refusal.reason);
    Ok(())
}

#[test]
fn provider_no_up_machine_can_run_is_refused() -> anyhow::Result<()> {
    let machines = [
        machine("omit", true, knows_all(&[(Capability::AgyCli, false)])),
        machine("mac", true, knows_all(&[(Capability::AgyCli, false)])),
        machine("deus", false, knows_all(&[(Capability::AgyCli, true)])),
    ];
    let Err(refusal) = check(
        "steerer.model",
        &model("agy/gemini-low"),
        &ProviderPolicy::default(),
        &machines,
    ) else {
        anyhow::bail!("no up machine can run agy");
    };
    assert!(
        refusal.reason.contains("no machine that is up"),
        "{}",
        refusal.reason
    );
    Ok(())
}

#[test]
fn partially_runnable_value_is_stored_with_not_run_on() -> anyhow::Result<()> {
    let machines = [
        machine("omit", true, knows_all(&[(Capability::AgyCli, true)])),
        machine("infra", true, knows_all(&[(Capability::AgyCli, false)])),
        machine("ha", true, Capabilities::default()),
    ];
    let Ok(not_run_on) = check(
        "judge_worker.model",
        &model("agy/gemini-low"),
        &ProviderPolicy::default(),
        &machines[..2],
    ) else {
        anyhow::bail!("omit can run it");
    };
    let names: Vec<&str> = not_run_on.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["infra"]);
    assert!(
        not_run_on[0].reason.contains("the agy CLI"),
        "{}",
        not_run_on[0].reason
    );

    let Ok(not_run_on) = check(
        "judge_worker.model",
        &model("claude/haiku"),
        &ProviderPolicy::default(),
        &machines,
    ) else {
        anyhow::bail!("a machine that has not reported what it can run is not refused");
    };
    let ha = not_run_on.iter().find(|row| row.name == "ha");
    assert!(
        ha.is_some_and(|row| row.reason == "has not reported what it can run"),
        "{not_run_on:?}"
    );
    Ok(())
}

#[test]
fn check_with_unprobed_up_machine_not_refused() -> anyhow::Result<()> {
    let machines = [
        machine(
            "omit",
            true,
            knows_all(&[
                (Capability::AgyCli, true),
                (Capability::OpenRouterKey, true),
                (Capability::LocalLlmEndpoint, true),
                (Capability::LocalLlmKey, true),
                (Capability::ClaudeCli, true),
                (Capability::CodexCli, true),
            ]),
        ),
        machine("infra", true, Capabilities::default()),
    ];
    for value in [
        "deepseek/deepseek-v4",
        "local/gemma-4-12b",
        "claude/haiku",
        "codex/gpt-6-luna",
        "agy/gemini-low",
    ] {
        let not_run_on = match check(
            "judge_worker.model",
            &model(value),
            &ProviderPolicy::default(),
            &machines,
        ) {
            Ok(not_run_on) => not_run_on,
            Err(refusal) => anyhow::bail!("{value} is refused: {refusal:?}"),
        };
        let names: Vec<(&str, &str)> = not_run_on
            .iter()
            .map(|row| (row.name.as_str(), row.reason.as_str()))
            .collect();
        assert_eq!(
            names,
            [("infra", "has not reported what it can run")],
            "{value}"
        );
    }
    Ok(())
}

#[test]
fn llm_provider_switch_checks_tier_models() -> anyhow::Result<()> {
    let machines = [machine(
        "omit",
        true,
        knows_all(&[(Capability::CodexCli, false)]),
    )];
    let Err(refusal) = check(
        "llm.provider",
        &model("codex"),
        &ProviderPolicy::default(),
        &machines,
    ) else {
        anyhow::bail!("switching every tier to codex needs a machine that runs codex");
    };
    assert!(refusal.reason.contains("codex/"), "{}", refusal.reason);
    assert!(
        check(
            "llm.provider",
            &model("per_role"),
            &ProviderPolicy::default(),
            &machines
        )
        .is_ok()
    );
    Ok(())
}

#[test]
fn side_call_chain_is_refused_only_when_no_link_runs_anywhere() -> anyhow::Result<()> {
    let machines = [machine(
        "omit",
        true,
        knows_all(&[
            (Capability::ClaudeCli, true),
            (Capability::LocalLlmEndpoint, false),
        ]),
    )];
    let chain = serde_json::json!(["local/gemma-4-12b", "claude/haiku"]);
    assert_eq!(
        check(
            "side_calls.models",
            &chain,
            &ProviderPolicy::default(),
            &machines
        ),
        Ok(Vec::new())
    );
    let chain = serde_json::json!(["local/gemma-4-12b"]);
    assert!(
        check(
            "side_calls.models",
            &chain,
            &ProviderPolicy::default(),
            &machines
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn unchecked_key_is_never_refused() -> anyhow::Result<()> {
    let machines = [machine("omit", true, knows_all(&[]))];
    assert_eq!(
        check(
            "embedding.url",
            &model("http://x"),
            &ProviderPolicy::default(),
            &machines
        ),
        Ok(Vec::new())
    );
    Ok(())
}

mod db {
    use std::sync::Arc;

    use serde_json::json;
    use tokio::sync::Mutex;
    use uuid::Uuid;

    use crate::change_log::ChangeSource;
    use crate::config::SettingsWriteGuard;
    use crate::machine_state::join::join_as;
    use crate::machine_state::{Capability, CapabilityRow};
    use crate::settings::meta_turn_judge;
    use crate::settings::service::{SettingsService, SettingsServiceError};
    use crate::store::persistence::PersistHandle;
    use crate::store::persistence::change_log::ChangeLogFilter;
    use crate::store::persistence::test_support;

    async fn up_machine_without_codex(persist: &PersistHandle) -> anyhow::Result<()> {
        let uuid = Uuid::new_v4();
        let machine = persist.clone().as_machine(uuid);
        join_as(&machine, uuid, "no-codex", &[]).await?;
        machine
            .record_capabilities(&[
                CapabilityRow::new(
                    Capability::CodexCli,
                    false,
                    Some("not logged in".to_owned()),
                ),
                CapabilityRow::new(Capability::OpenRouterKey, true, None),
            ])
            .await?;
        sqlx::query(
            "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, heartbeat_at)
             VALUES ($1, $2, 'shared', now())",
        )
        .bind(uuid)
        .bind(Uuid::new_v4())
        .execute(persist.pool())
        .await?;
        Ok(())
    }

    async fn service_for(persist: &PersistHandle) -> anyhow::Result<Arc<SettingsService>> {
        SettingsService::reconcile_on_startup(
            crate::mike_state::InForce::default(),
            Arc::new(Mutex::new(SettingsWriteGuard)),
            persist.clone(),
        )
        .await
    }

    #[tokio::test]
    async fn refused_write_writes_no_change_log_row() -> anyhow::Result<()> {
        let Some(db) = test_support::acquire_ephemeral_db().await? else {
            return Ok(());
        };
        let persist = db.persist().await?;
        up_machine_without_codex(&persist).await?;
        let service = service_for(&persist).await?;

        let refused = service
            .set("judge_worker.model", json!("codex/gpt-6-sol"))
            .await;
        assert!(
            matches!(&refused, Err(SettingsServiceError::NotRunnable { machines, .. }) if machines == &["no-codex".to_owned()]),
            "{refused:?}"
        );
        let changes = persist
            .list_config_changes(&ChangeLogFilter {
                subject_key: Some("judge_worker.model".to_owned()),
                limit: 10,
                ..ChangeLogFilter::default()
            })
            .await?;
        assert!(changes.is_empty(), "{changes:?}");
        let stored: Option<serde_json::Value> = sqlx::query_scalar(
            "SELECT value FROM config.settings WHERE key = 'judge_worker.model'",
        )
        .fetch_optional(persist.pool())
        .await?;
        assert_eq!(stored, None);
        db.cleanup().await
    }

    #[tokio::test]
    async fn follow_provider_change_skips_refused_move() -> anyhow::Result<()> {
        let Some(db) = test_support::acquire_ephemeral_db().await? else {
            return Ok(());
        };
        let persist = db.persist().await?;
        let components = json!({"model": "google/gemini-3.8-flash", "system_prompt": "judge"});
        let sha = crate::eval::bundles::content_sha256(&components);
        let bundle: i64 = sqlx::query_scalar(
            "INSERT INTO eval.bundles (role, subject_key, origin, status, components, content_sha256, build_sha, build_dirty, cause, promoted_at)
             VALUES ('turn_judge', '', 'candidate', 'live', $1, $2, 'test', false, '{}'::jsonb, now()) RETURNING id",
        )
        .bind(&components)
        .bind(sha)
        .fetch_one(persist.pool())
        .await?;
        let service = service_for(&persist).await?;
        service
            .set(meta_turn_judge::LIVE_BUNDLE_ID_KEY, json!(bundle))
            .await?;
        up_machine_without_codex(&persist).await?;
        persist
            .upsert_setting("llm.provider", &json!("codex"))
            .await?;
        let service = service_for(&persist).await?;

        let swaps = service
            .follow_provider_change(&ChangeSource::internal())
            .await;

        assert!(swaps.is_empty(), "{swaps:?}");
        assert_eq!(
            service.live_pointer(meta_turn_judge::LIVE_BUNDLE_ID_KEY),
            Some(bundle)
        );
        db.cleanup().await
    }
}
