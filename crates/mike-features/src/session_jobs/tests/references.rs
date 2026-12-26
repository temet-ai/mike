use serde_json::json;

use super::recovery::take;
use super::*;
use crate::analysis::EmbeddingService;
use crate::analysis::embeddings::EmbeddingConfig;
use crate::features_settings::sections::session_judge::SessionJudgeConfig;
use crate::judge_worker::session_end::config::SessionJudgeV3Config;
use crate::judge_worker::session_end::live::{LivePoll, verdict_row};
use crate::judge_worker::session_end::rubric::RUBRIC_ID;
use crate::judge_worker::session_end::run::SessionJudgementV3;
use crate::judge_worker::session_poll::cycle::SessionJudgeCtx;
use crate::judge_worker::session_poll::digest::JudgeVerdict;
use crate::judge_worker::session_poll::{effects, resolve_session_judge_runtime};
use crate::llm::{CallUsage, OpenRouterClient};
use crate::settings::SettingsOverlay;
use crate::store::persistence::SessionForJudgment;
use crate::store::persistence::operator_turns::projection::{ProjectionMode, ProjectionParams};

type References = (Option<String>, Vec<Uuid>);

fn silent_client() -> anyhow::Result<OpenRouterClient> {
    Ok(OpenRouterClient::new(
        "sk-test".to_owned(),
        "test/model".to_owned(),
        Some("http://127.0.0.1:1".to_owned()),
        None,
    )?)
}

async fn judge_job(fx: &Fixture, sid: i64) -> anyhow::Result<Input> {
    sqlx::query("SELECT state.queue_session_input($1,'session_judge','digest',0,NULL,NULL,now())")
        .bind(sid)
        .execute(fx.persist.pool())
        .await?;
    take(&fx.persist, "session_judge", fx.executor).await
}

async fn published(fx: &Fixture, session: Uuid) -> anyhow::Result<References> {
    let effect = take(&fx.persist, "judge_effect", fx.executor).await?;
    let params = ProjectionParams {
        live_bundle_id: 0,
        confidence_threshold: 0.0,
        mode: ProjectionMode::Apply,
        session_judge_live_bundle_id: 0,
    };
    effects::publish(&fx.persist, &effect, &params).await?;
    Ok(sqlx::query_as(
        "SELECT related_by, related_session_ids FROM memory.session_knowledge WHERE session_id = $1",
    )
    .bind(session)
    .fetch_one(fx.persist.pool())
    .await?)
}

#[tokio::test]
async fn related_by_centroid_is_published_with_a_poll_verdict() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (sid, uuid) = fx.session("interactive").await?;
    let (_, neighbour) = fx.session("interactive").await?;
    let job = judge_job(&fx, sid).await?;
    let runtime =
        resolve_session_judge_runtime(&SettingsOverlay::default(), &SessionJudgeConfig::default());
    let ctx = SessionJudgeCtx {
        persist: &fx.persist,
        llm: &silent_client()?,
        embedding: &EmbeddingService::new(&EmbeddingConfig::default()),
        runtime: &runtime,
        rubric_version: 1,
        jev: None,
    };
    let session = SessionForJudgment {
        session_db_id: sid,
        session_id: uuid.to_string(),
        needs_verdict: true,
    };
    let verdict = JudgeVerdict {
        outcome: "success".into(),
        quality_score: 1.0,
        quality_unknown: false,
        rationale: "it shipped".into(),
        overview: String::new(),
        topics: Vec::new(),
        learnings: Vec::new(),
    };

    let stored = effects::legacy(&ctx, &job, &session, &verdict, &[neighbour], b"digest").await?;
    assert!(stored.is_some());

    let expected = (Some("centroid".to_owned()), vec![neighbour]);
    assert_eq!(published(&fx, uuid).await?, expected);
    fx.db.cleanup().await
}

fn session_end_judgement() -> anyhow::Result<SessionJudgementV3> {
    Ok(SessionJudgementV3 {
        verdict: serde_json::from_value(json!({
            "outcome": "success", "quality_score": 1.0, "rationale": "it shipped",
            "overview": "", "topics": [], "learnings": [], "end_label": "done",
            "end_evidence": "", "end_confidence": "high", "failure": "",
            "failure_tags": [], "severity": "none"
        }))?,
        facts: None,
        rule_fired: None,
        end: None,
        input_text: "the end of the session".to_owned(),
        digest_version: "v1".to_owned(),
        as_of: chrono::Utc::now(),
        usage: CallUsage::default(),
        quality_unknown: false,
    })
}

#[tokio::test]
async fn related_by_none_is_published_with_a_session_end_verdict() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (sid, uuid) = fx.session("interactive").await?;
    let job = judge_job(&fx, sid).await?;
    let poll = LivePoll {
        persist: &fx.persist,
        llm: &silent_client()?,
        embedding: &EmbeddingService::new(&EmbeddingConfig::default()),
        bundle_id: 0,
        lookback_hours: 24,
        max_attempts_per_day: 5,
        batch: 1,
        turn_judge_live_bundle_id: 0,
        turn_confidence_threshold: 0.5,
        jev: None,
        config_memo: Default::default(),
    };
    let config = SessionJudgeV3Config {
        model: "test/model".to_owned(),
        reasoning_effort: None,
        max_output_tokens: None,
        rubric_id: RUBRIC_ID,
        digest_budget_chars: 1_000,
        default_rules: Vec::new(),
    };
    let judged = session_end_judgement()?;
    let row = verdict_row(&judged, &config, sid, "live", None);

    effects::v3(&poll, &job, &row, &judged, None).await?;

    assert_eq!(
        published(&fx, uuid).await?,
        (Some("none".to_owned()), Vec::new())
    );
    fx.db.cleanup().await
}
