use super::*;
pub(crate) use crate::web_base::capability::{CapabilityRow, CapabilityState};

#[derive(Debug, Clone, Serialize)]
pub(crate) struct CapabilityOut {
    #[serde(flatten)]
    pub(crate) row: CapabilityRow,
    pub(crate) affects_sessions: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) work: Option<Vec<crate::store::persistence::state::actor_work::ActorWork>>,
}

impl std::ops::Deref for CapabilityOut {
    type Target = CapabilityRow;

    fn deref(&self) -> &CapabilityRow {
        &self.row
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct CapabilitiesResponse {
    pub(crate) capabilities: Vec<CapabilityOut>,
}

pub(crate) async fn capabilities(State(state): State<AppState>) -> Json<CapabilitiesResponse> {
    let toggles = state.in_force.toggles();
    let steering = steering_capability(&state, toggles.steerer).await;
    crate::api::handlers::health::facts::note_settled(
        state.persist().is_some(),
        state.embedding_service().is_enabled(),
    );
    let alerts = crate::mike_state::evaluate(
        &crate::mike_state::cache().current(),
        &crate::mike_state::local::snapshot(),
        chrono::Utc::now(),
    );
    let knowledge =
        crate::api::project_knowledge::embedding_capability(&state.knowledge_state()).await;
    let rerank = rerank_capability(&state);
    let weasel_intercept = weasel_intercept_capability(&state, toggles.weasel_intercept);
    let llm_credit = llm_credit_capability(&state).await;
    let remote_control_link = remote_control_link_capability(&state).await;
    let llm_worker_lease = llm_worker_lease_capability(&state).await;
    let llm_role_health = llm_role_health_capability(&state, &toggles).await;
    let worker_toggles = worker_toggles_capability(&state).await;
    let scheduled_jobs = scheduled_jobs_capability(&state).await;
    let db_cost = crate::db_cost::health::capability_row(
        state.persist().is_some(),
        crate::db_cost::current().as_deref(),
    );
    let memory_keeper = crate::memory_keeper::health::capability_row(
        state.persist().is_some(),
        toggles.memory_keeper,
        crate::worker_state::find(crate::memory_keeper::worker::WORKER.name)
            .map(|record| record.row())
            .as_ref(),
    );
    let prompt_cache = crate::cache_breaks::health::capability(&state).await;
    let thread_protocol = crate::cache_breaks::thread_protocol::capability(&state).await;
    let thread_delta_correction =
        crate::cache_breaks::thread_protocol::correction_capability(&state).await;

    let now = chrono::Utc::now();
    let work = crate::mike_state::work::current();
    let scoped_work = super::scoped_work::scoped_work_row(&work, now);
    let rows = super::capabilities_facts::merge(
        &alerts,
        vec![
            steering,
            super::capabilities_facts::placeholder("semantic_recall", "Semantic recall"),
            weasel_intercept,
            super::capabilities_facts::placeholder("persistence", "Persistence"),
            knowledge,
            rerank,
            llm_credit,
            remote_control_link,
            llm_worker_lease,
            llm_role_health,
            worker_toggles,
            scheduled_jobs,
            db_cost,
            memory_keeper,
            prompt_cache,
            thread_protocol,
            thread_delta_correction,
            scoped_work,
        ],
    );
    Json(CapabilitiesResponse {
        capabilities: super::scoped_work::with_work(rows, &work, now),
    })
}

async fn steering_capability(state: &AppState, enabled: bool) -> CapabilityRow {
    if !enabled {
        return CapabilityRow {
            id: "steering",
            label: "Steering & judges",
            state: CapabilityState::Off,
            detail: "Steering is disabled via the steerer feature toggle".to_owned(),
            fix: "Enable the steerer feature toggle at /settings/steering".to_owned(),
        };
    }
    let models = steerer_job_models(state);
    let providers = unique_providers(&models);
    let mut problems = Vec::new();
    for provider in &providers {
        if let Some(problem) = provider_problem(state, *provider).await {
            problems.push((*provider, problem));
        }
    }
    if problems.is_empty() {
        return steering_runtime_capability(state);
    }
    let detail = problems
        .iter()
        .map(|(provider, problem)| {
            format!(
                "Steerers on {} cannot run: {}",
                provider.display_name(),
                problem.detail
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    let all_down = problems.len() == providers.len();
    CapabilityRow {
        id: "steering",
        label: "Steering & judges",
        state: if all_down {
            CapabilityState::Inert
        } else {
            CapabilityState::Degraded
        },
        detail: format!(
            "Steering is enabled but {detail} — evaluations on an unavailable provider fail fast and skip"
        ),
        fix: problems
            .iter()
            .map(|(_, problem)| problem.fix.as_str())
            .collect::<Vec<_>>()
            .join(" "),
    }
}

fn steering_runtime_capability(state: &AppState) -> CapabilityRow {
    let health = crate::llm::health::snapshot();
    if health.consecutive_failures == 0 {
        return CapabilityRow {
            id: "steering",
            label: "Steering & judges",
            state: CapabilityState::Active,
            detail: format!(
                "Steering active — evaluating enrolled sessions with {}",
                state
                    .in_force
                    .settings()
                    .live_steerer_model(&state.config().steerer.model)
            ),
            fix: String::new(),
        };
    }
    let failures = health.consecutive_failures;
    let (why, fix) = health
        .last_failure
        .as_ref()
        .map(describe_steering_failure)
        .unwrap_or_else(|| {
            (
                "no failure detail was recorded".to_owned(),
                "Check OpenRouter connectivity and the steerer model at /settings/steering"
                    .to_owned(),
            )
        });
    let permanent = health
        .last_failure
        .as_ref()
        .is_some_and(|detail| is_permanent_steering_failure(detail.status));
    CapabilityRow {
        id: "steering",
        label: "Steering & judges",
        state: if permanent {
            CapabilityState::Inert
        } else {
            CapabilityState::Degraded
        },
        detail: if permanent {
            format!("Steering is inert — {why} ({failures} consecutive evaluation failure(s))")
        } else {
            format!("Steering degraded — {failures} consecutive evaluation failures; {why}")
        },
        fix,
    }
}

fn rerank_capability(state: &AppState) -> CapabilityRow {
    let health = rerank_health(state);
    CapabilityRow {
        id: "rerank",
        label: "Reranker",
        state: match health.state {
            RerankRowState::Off => CapabilityState::Off,
            RerankRowState::Ok => CapabilityState::Active,
            RerankRowState::Degraded => CapabilityState::Degraded,
            RerankRowState::Inert => CapabilityState::Inert,
        },
        detail: health.detail,
        fix: health.fix.unwrap_or_default(),
    }
}

fn weasel_intercept_capability(state: &AppState, enabled: bool) -> CapabilityRow {
    let forbidden_word_count = state
        .in_force
        .settings()
        .features
        .get::<crate::features_settings::WeaselOverlay>()
        .forbidden_words
        .len();
    if !enabled {
        CapabilityRow {
            id: "weasel_intercept",
            label: "Weasel intercept",
            state: CapabilityState::Off,
            detail: "Weasel intercept is disabled via the weasel_intercept feature toggle"
                .to_owned(),
            fix: "Enable the weasel_intercept feature toggle at /settings/flagging".to_owned(),
        }
    } else if forbidden_word_count == 0 {
        CapabilityRow {
            id: "weasel_intercept",
            label: "Weasel intercept",
            state: CapabilityState::Inert,
            detail: "Weasel intercept is enabled but no forbidden words are configured — \
                     the response scan never matches"
                .to_owned(),
            fix: "Add forbidden words at /settings/flagging".to_owned(),
        }
    } else {
        CapabilityRow {
            id: "weasel_intercept",
            label: "Weasel intercept",
            state: CapabilityState::Active,
            detail: format!(
                "Weasel intercept active — scanning streamed responses against \
                 {forbidden_word_count} forbidden word(s); non-streamed responses are recorded \
                 as not scanned"
            ),
            fix: String::new(),
        }
    }
}

#[cfg(test)]
#[path = "capabilities_rerank_tests.rs"]
mod capabilities_rerank_tests;

#[cfg(test)]
mod weasel_capability_tests {

    use super::*;
    use crate::feature_toggles::FeatureToggles;
    use crate::settings::SettingsOverlay;

    async fn state_with_live_overlay(words: &[&str]) -> anyhow::Result<AppState> {
        let state = AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
        assert!(
            state
                .config()
                .sections
                .get::<crate::features_settings::WeaselInterceptConfig>()
                .forbidden_words
                .is_empty(),
            "the boot config must hold no forbidden words for these tests to mean anything"
        );
        state.in_force.set_toggles(FeatureToggles {
            weasel_intercept: true,
            ..FeatureToggles::default()
        });
        let mut overlay = SettingsOverlay::default();
        overlay
            .features
            .update::<crate::features_settings::WeaselOverlay>(|o| {
                o.forbidden_words = words.iter().map(|w| (*w).to_owned()).collect();
            });
        state.in_force.set_settings(overlay);
        Ok(state)
    }

    fn weasel_row(payload: &CapabilitiesResponse) -> anyhow::Result<&CapabilityRow> {
        payload
            .capabilities
            .iter()
            .find(|row| row.id == "weasel_intercept")
            .map(|out| &out.row)
            .ok_or_else(|| anyhow::anyhow!("capabilities response must carry a weasel row"))
    }

    #[tokio::test]
    async fn weasel_active_when_the_live_overlay_holds_words_and_boot_config_holds_none()
    -> anyhow::Result<()> {
        let state = state_with_live_overlay(&["pre-existing"]).await?;

        let Json(payload) = capabilities(State(state)).await;
        let row = weasel_row(&payload)?;

        assert_eq!(row.state, CapabilityState::Active, "{}", row.detail);
        assert!(row.detail.contains("1 forbidden word"), "{}", row.detail);
        assert!(row.detail.contains("non-streamed"), "{}", row.detail);
        Ok(())
    }

    #[tokio::test]
    async fn weasel_inert_when_the_live_overlay_holds_no_words() -> anyhow::Result<()> {
        let state = state_with_live_overlay(&[]).await?;

        let Json(payload) = capabilities(State(state)).await;
        let row = weasel_row(&payload)?;

        assert_eq!(row.state, CapabilityState::Inert);
        assert!(!row.fix.is_empty());
        Ok(())
    }
}
