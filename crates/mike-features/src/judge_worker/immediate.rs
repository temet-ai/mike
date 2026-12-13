use crate::session_jobs::Actor;
use crate::state::AppState;
use crate::store::persistence::PersistError;
use crate::store::persistence::scoped_work::inputs::{Completion, Input};
use tokio_util::sync::CancellationToken;

use crate::llm::OpenRouterClient;
use crate::mike_state::InForce;
use crate::store::persistence::PersistHandle;

use super::live_judge::{LiveJudge, announce_bundle, load_live_bundle};
use super::live_shared::LiveJudgeShared;
use crate::worker_state::{Cadence, WorkerSpec};

pub const WORKER: WorkerSpec =
    WorkerSpec::new("judge_worker:immediate", Cadence::Event { backstop: None });

pub struct ImmediateJudge {
    pub persist: PersistHandle,
    pub llm: OpenRouterClient,
    pub key_slot: crate::llm::key::OpenRouterKeySlot,
    pub toggles: InForce,
    pub settings: InForce,
    pub shared: LiveJudgeShared,
    pub judge_cfg: crate::config::steerer::JudgeConfig,
    pub shutdown: CancellationToken,
}

impl ImmediateJudge {
    fn live_judge<'a>(
        &'a self,
        llm: &'a OpenRouterClient,
        bundle: &'a super::live_judge::LiveBundle,
    ) -> LiveJudge<'a> {
        let overlay = self.settings.settings();
        LiveJudge {
            persist: &self.persist,
            llm,
            shared: &self.shared,
            bundle,
            threshold: overlay
                .judge_worker_confidence_threshold
                .unwrap_or(self.judge_cfg.confidence_threshold),
            session_judge_bundle_id: overlay.session_judge_live_bundle_id,
            backoff_base_secs: self.judge_cfg.backoff_base_secs,
            backoff_max_secs: self.judge_cfg.backoff_max_secs,
            jev: crate::llm::decisions::point::Decider::for_point(
                llm,
                &self.persist,
                self.toggles.toggles().decisions,
                &overlay,
                crate::analysis::judge::jev::POINT,
            ),
        }
    }
}

pub(super) fn spawn(state: &AppState, shared: LiveJudgeShared) {
    crate::session_jobs::spawn(state, Actor::Turn, WORKER, move |state, job| {
        let shared = shared.clone();
        async move { process(state, job, shared).await }
    });
}

async fn process(
    state: AppState,
    job: Input,
    shared: LiveJudgeShared,
) -> Result<Completion, PersistError> {
    let Some(persist) = state.persist.as_ref() else {
        return Ok(Completion::Skip);
    };
    let Some(llm) = state.judge_llm.as_ref() else {
        return Ok(Completion::Wait("client", 60));
    };
    let overlay = state.in_force.settings();
    let cfg = state.config().steerer.judge.clone();
    let session = job.claim.session_id();
    let bundle = overlay.turn_judge_live_bundle_id;
    if job.event != "facts" {
        crate::dossier::worker::build_for_sessions(persist, &[session])
            .await
            .map_err(|e| PersistError::DataInvariant(e.to_string()))?;
    }
    let Some(turn) = job.claim.input_turn_id else {
        return Ok(Completion::Empty);
    };
    if bundle <= 0 {
        if job.event != "closed" {
            return Ok(Completion::Empty);
        }
        return super::turn_sweep::process_legacy(&state, persist, llm, &cfg, turn).await;
    }
    if job.event != "facts" {
        return Ok(Completion::Empty);
    }
    let delay = if overlay.turn_judge_immediate {
        chrono::Duration::milliseconds(overlay.turn_judge_immediate_delay_ms.max(0))
    } else {
        chrono::Duration::seconds(i64::try_from(cfg.interval_secs).unwrap_or(60))
    };
    let remaining = job.claim.input_changed_at + delay - chrono::Utc::now();
    if remaining > chrono::Duration::zero() {
        return Ok(Completion::Wait(
            "settling",
            i32::try_from(remaining.num_seconds() + 1).unwrap_or(60),
        ));
    }
    if !state.in_force.toggles().judge_worker {
        return Ok(Completion::Wait("toggle_off", 60));
    }
    let Some(client) = crate::llm::key::keyed_client(llm, &state.steerer_openrouter_key) else {
        return Ok(Completion::Wait("client", 60));
    };
    let Some(bundle) = load_live_bundle(persist, &shared, bundle).await else {
        return Ok(Completion::Wait("bundle", 60));
    };
    announce_bundle(persist, &shared, &bundle).await;
    let immediate = ImmediateJudge {
        persist: persist.clone(),
        llm: client.clone(),
        key_slot: state.steerer_openrouter_key.clone(),
        toggles: state.in_force.clone(),
        settings: state.in_force.clone(),
        shared,
        judge_cfg: cfg,
        shutdown: state.shutdown(),
    };
    super::live_judge::process_input(&immediate.live_judge(&client, &bundle), turn).await
}

#[cfg(any(test, feature = "test-seams"))]
mod test_support {
    use super::super::live_judge::judge_and_promote;
    use super::super::turn_sweep::reserve_claim_batch;
    use super::*;
    use crate::circuit_breaker::CircuitBreaker;
    use crate::logged::ok_or_warn;
    use crate::session_state::actors;
    use crate::settings::SettingsOverlay;
    use crate::store::models::ProxyEvent;
    use std::time::Duration;
    const PER_SESSION_LIMIT: i64 = 5;
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(in crate::judge_worker) struct ImmediateTarget {
        pub bundle_id: i64,
        pub delay: Duration,
    }

    pub(super) fn immediate_target(
        judge_worker_on: bool,
        overlay: &SettingsOverlay,
        human_prompt: &str,
    ) -> Option<ImmediateTarget> {
        if !judge_worker_on
            || !overlay.turn_judge_immediate
            || overlay.turn_judge_live_bundle_id <= 0
        {
            return None;
        }
        if !crate::wire::genuine::is_genuine_text(human_prompt) {
            return None;
        }
        Some(ImmediateTarget {
            bundle_id: overlay.turn_judge_live_bundle_id,
            delay: Duration::from_millis(
                u64::try_from(overlay.turn_judge_immediate_delay_ms).unwrap_or(0),
            ),
        })
    }

    impl ImmediateJudge {
        pub(in crate::judge_worker) fn target_for(
            &self,
            event: &ProxyEvent,
        ) -> Option<(String, ImmediateTarget)> {
            let ProxyEvent::OperatorTurnClosed {
                session_id,
                human_prompt,
                ..
            } = event
            else {
                return None;
            };
            let target = immediate_target(
                self.toggles.toggles().judge_worker,
                &self.settings.settings(),
                human_prompt,
            )?;
            Some((session_id.clone(), target))
        }

        pub(in crate::judge_worker) async fn judge_session(
            &self,
            session_uuid: &str,
            target: ImmediateTarget,
            breaker: &mut CircuitBreaker,
        ) -> usize {
            self.try_judge_session(session_uuid, target, breaker)
                .await
                .unwrap_or(0)
        }

        async fn claim_session(&self, session_uuid: &str, bundle_id: i64) -> Option<Vec<i64>> {
            let session_db_id = ok_or_warn(
                self.persist.resolve_session_db_id(session_uuid).await,
                "immediate_judge.session_lookup",
            )??;
            if !actors::decide_one(
                &self.persist,
                &super::super::turn_sweep::POLICY,
                session_db_id,
            )
            .await
            .acts()
            {
                return None;
            }
            ok_or_warn(
                crate::dossier::worker::build_for_sessions(&self.persist, &[session_db_id]).await,
                "immediate_judge.turn_facts_build",
            );
            let ids = ok_or_warn(
                self.persist
                    .claim_live_candidates_for_session(session_db_id, bundle_id, PER_SESSION_LIMIT)
                    .await,
                "immediate_judge.claim",
            )?;
            (!ids.is_empty()).then_some(ids)
        }

        async fn try_judge_session(
            &self,
            session_uuid: &str,
            target: ImmediateTarget,
            breaker: &mut CircuitBreaker,
        ) -> Option<usize> {
            let ids = self.claim_session(session_uuid, target.bundle_id).await?;
            let judged = self.judge_claimed(&ids, target, breaker).await;
            if judged.is_none() {
                ok_or_warn(
                    self.persist.release_judge_leases(&ids).await,
                    "immediate_judge.release_leases",
                );
            }
            judged
        }

        async fn judge_claimed(
            &self,
            ids: &[i64],
            target: ImmediateTarget,
            breaker: &mut CircuitBreaker,
        ) -> Option<usize> {
            let llm = crate::llm::key::keyed_client(&self.llm, &self.key_slot)?;
            let bundle = load_live_bundle(&self.persist, &self.shared, target.bundle_id).await?;
            announce_bundle(&self.persist, &self.shared, &bundle).await;
            let reservation =
                reserve_claim_batch(&llm, false, i64::try_from(ids.len()).unwrap_or(1)).ok()?;
            let judge = self.live_judge(&llm, &bundle);
            Some(
                judge_and_promote(&judge, &reservation, breaker, ids)
                    .await
                    .promoted,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::immediate_target;
    use crate::settings::SettingsOverlay;

    fn overlay(bundle: i64, immediate: bool) -> SettingsOverlay {
        SettingsOverlay {
            turn_judge_live_bundle_id: bundle,
            turn_judge_immediate: immediate,
            ..SettingsOverlay::default()
        }
    }

    #[test]
    fn machine_text_prompt_is_ignored() {
        let o = overlay(3, true);
        assert!(
            immediate_target(
                true,
                &o,
                "[SYSTEM NOTIFICATION - NOT USER INPUT] a task finished"
            )
            .is_none()
        );
        assert!(immediate_target(true, &o, "please add the retry and run the tests").is_some());
    }

    #[test]
    fn live_bundle_zero_disables_handler() {
        assert!(immediate_target(true, &overlay(0, true), "please add the retry").is_none());
        assert!(immediate_target(true, &overlay(3, false), "please add the retry").is_none());
        assert!(immediate_target(false, &overlay(3, true), "please add the retry").is_none());
    }

    #[test]
    fn the_delay_comes_from_the_setting() {
        let o = SettingsOverlay {
            turn_judge_immediate_delay_ms: 900,
            ..overlay(3, true)
        };
        let target = immediate_target(true, &o, "please add the retry");
        assert_eq!(target.map(|t| t.delay.as_millis()), Some(900));
    }
}
