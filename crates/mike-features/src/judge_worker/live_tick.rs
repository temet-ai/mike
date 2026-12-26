use std::time::Duration;

use crate::circuit_breaker::CircuitBreaker;
use crate::config::steerer::JudgeConfig;
use crate::llm::OpenRouterClient;
use crate::logged::ok_or_warn;
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;

use super::catch_up::LOOKED_FOR_EVERY_SECS;
use super::live_judge::{
    LiveJudge, announce_bundle, load_live_bundle, reproject_final, run_live_sweep,
};
use super::live_shared::LiveJudgeShared;
use super::reach::Reach;

pub struct LiveTick<'a> {
    pub persist: &'a PersistHandle,
    pub llm: &'a OpenRouterClient,
    pub shared: &'a LiveJudgeShared,
    pub overlay: &'a SettingsOverlay,
    pub judge_cfg: &'a JudgeConfig,
    pub decisions_on: bool,
    pub local: Option<crate::local_judge::LocalJudge>,
    pub catch_up: bool,
}

pub const QUEUE_RECONCILE_SECS: i64 = 3_600;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LiveTickReport {
    pub promoted: usize,
    pub rejudged: usize,
    pub defer: Option<Duration>,
}

#[cfg(any(test, feature = "test-seams"))]
pub async fn run_live_tick(t: LiveTick<'_>, breaker: &mut CircuitBreaker) -> LiveTickReport {
    run_tick(t, breaker, true).await
}

pub(super) async fn run_history(t: LiveTick<'_>, breaker: &mut CircuitBreaker) -> LiveTickReport {
    run_tick(t, breaker, false).await
}

async fn run_tick(
    t: LiveTick<'_>,
    breaker: &mut CircuitBreaker,
    include_live: bool,
) -> LiveTickReport {
    let Some(bundle) =
        load_live_bundle(t.persist, t.shared, t.overlay.turn_judge_live_bundle_id).await
    else {
        return LiveTickReport::default();
    };
    announce_bundle(t.persist, t.shared, &bundle).await;
    reconcile_queue(&t, bundle.id).await;
    let judge = LiveJudge {
        persist: t.persist,
        llm: t.llm,
        shared: t.shared,
        bundle: &bundle,
        threshold: t
            .overlay
            .judge_worker_confidence_threshold
            .unwrap_or(t.judge_cfg.confidence_threshold),
        session_judge_bundle_id: t.overlay.session_judge_live_bundle_id,
        backoff_base_secs: t.judge_cfg.backoff_base_secs,
        backoff_max_secs: t.judge_cfg.backoff_max_secs,
        jev: crate::llm::decisions::point::Decider::for_point(
            t.persist,
            t.decisions_on,
            t.overlay,
            crate::analysis::judge::jev::POINT,
        ),
        local: t.local.clone(),
        reach: Reach::Live,
    };
    let window_days = t.overlay.turn_judge_live_window_days;
    let sweep = if include_live {
        let batch = t
            .overlay
            .judge_worker_batch_size
            .unwrap_or(t.judge_cfg.batch_size);
        run_live_sweep(
            &judge,
            breaker,
            batch,
            window_days,
            super::claim_gate::settle_for(t.overlay.turn_judge_immediate),
        )
        .await
    } else {
        super::turn_sweep::SweepReport::labeled(0)
    };
    begin_a_catch_up(&t, &judge).await;
    let rejudged = super::rejudge::drain(&judge, breaker, t.catch_up).await;
    reproject_final(&judge, window_days).await;
    LiveTickReport {
        promoted: sweep.labeled,
        rejudged,
        defer: sweep.defer,
    }
}

async fn begin_a_catch_up(t: &LiveTick<'_>, judge: &LiveJudge<'_>) {
    let now = chrono::Utc::now();
    if !t.catch_up
        || !t
            .shared
            .may_look_for_history(now.timestamp(), LOOKED_FOR_EVERY_SECS)
    {
        return;
    }
    ok_or_warn(
        super::catch_up::begin(judge, t.overlay, now).await,
        "live_judge.catch_up",
    );
}

async fn reconcile_queue(t: &LiveTick<'_>, bundle_id: i64) {
    let now_unix = chrono::Utc::now().timestamp();
    if !t
        .shared
        .queue_reconcile_due(bundle_id, now_unix, QUEUE_RECONCILE_SECS)
    {
        return;
    }
    match t.persist.reconcile_judge_queue(bundle_id).await {
        Ok(done) => {
            t.shared.note_queue_reconciled(bundle_id, now_unix);
            log_queue_reconciled(bundle_id, done.queued, done.dequeued);
        }
        Err(error) => log_queue_reconcile_failed(bundle_id, &error),
    }
}

fn log_queue_reconciled(bundle_id: i64, queued: i64, dequeued: i64) {
    tracing::info!(
        bundle_id,
        queued,
        dequeued,
        "live judge: queue column reconciled"
    );
}

fn log_queue_reconcile_failed(bundle_id: i64, error: &impl std::fmt::Display) {
    tracing::warn!(%error, bundle_id, "live judge: queue column reconcile failed");
}
