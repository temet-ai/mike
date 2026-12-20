use chrono::{Duration, Utc};
use serde_json::{Value, json};

use super::fixture::{Session, Stage, bash};

async fn visit(stage: &Stage, session: Session, target: &str) -> anyhow::Result<i32> {
    let turn = stage.turn(session, &bash(&[target]), "It is done.").await?;
    let job = stage.judge(session, turn, stage.here).await?;
    Ok(stage.saved(&job).await?.version)
}

async fn change(stage: &Stage, change: &Value) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE state.actor_checkpoints SET conversation=conversation||$1
          WHERE version=(SELECT max(version) FROM state.actor_checkpoints)",
    )
    .bind(change)
    .execute(stage.db.pool())
    .await?;
    Ok(())
}

async fn why(stage: &Stage) -> anyhow::Result<String> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(body->'written'->>'started', body->>'written')
           FROM state.actor_checkpoints ORDER BY version DESC LIMIT 1",
    )
    .fetch_one(stage.db.pool())
    .await?)
}

#[tokio::test]
async fn a_continued_conversation_expires_and_recovers() -> anyhow::Result<()> {
    let mut stage = Stage::new().await?;
    stage
        .claude
        .says(false, &[("It ships.", "not_done", "req 1")])?;
    let session = stage.session(&[]).await?;
    assert_eq!(visit(&stage, session, "target-1").await?, 1);
    assert_eq!(visit(&stage, session, "target-2").await?, 2);
    let said = stage.claude.calls()?;
    assert_eq!(said[1].from, "c0");
    assert!(said[1].input.contains("target-2"));
    assert!(!said[1].input.contains("target-1"));
    assert!(said[1].input.contains("1. It ships."));
    assert_eq!(why(&stage).await?, "continued");

    stage.claude.forget_conversations()?;
    assert_eq!(visit(&stage, session, "target-3").await?, 3);
    let said = stage.claude.calls()?;
    assert_eq!(said.len(), 4);
    assert_eq!((&*said[2].from, &*said[3].from), ("c1", ""));
    let full = &said[3].input;
    assert!(full.contains("Assessment so far (version 2)"), "{full}");
    assert!(full.contains("target-3") && full.contains("Please finish the work."));
    assert_eq!(why(&stage).await?, "lost");
    let fences = "SELECT count(DISTINCT admission_id) FROM state.session_calls";
    assert_eq!(stage.count(fences).await?, 3, "one attempt for each visit");

    let ago = |minutes| Utc::now() - Duration::minutes(minutes);
    let cases = [
        (json!({"answered_at": ago(56)}), "too_old"),
        (
            json!({"cached_secs": 300, "answered_at": ago(5)}),
            "too_old",
        ),
        (json!({"tokens": 24_001}), "too_long"),
        (json!({"prompt": "another"}), "other_prompt"),
    ];
    for (version, (changed, because)) in (4..).zip(cases) {
        change(&stage, &changed).await?;
        assert_eq!(visit(&stage, session, "next").await?, version);
        assert_eq!(why(&stage).await?, because);
    }
    stage.keep_verdicts(false);
    visit(&stage, session, "last").await?;
    assert_eq!(why(&stage).await?, "unsaved");
    let said = stage.claude.calls()?;
    assert!(said[4..].iter().all(|s| s.from.is_empty()));
    let kept = "SELECT count(*) FROM state.actor_checkpoints
                 WHERE version=(SELECT max(version) FROM state.actor_checkpoints)
                   AND conversation IS NOT NULL";
    assert_eq!(stage.count(kept).await?, 0);
    let one_thread = "SELECT count(DISTINCT work_id) FROM state.actor_checkpoints";
    assert_eq!(stage.count(one_thread).await?, 1);
    stage.cleanup().await
}

#[tokio::test]
async fn an_answer_mike_never_accepted_leaves_no_trace() -> anyhow::Result<()> {
    let stage = Stage::new().await?;
    stage
        .claude
        .says(false, &[("It ships.", "partial", "req 1")])?;
    let session = stage.session(&[]).await?;
    visit(&stage, session, "turn 42").await?;
    stage
        .claude
        .says(true, &[("It ships. MARK", "not_done", "req 1")])?;
    let turn = stage
        .turn(session, &bash(&["turn 43"]), "It is done.")
        .await?;
    stage.queue(session, turn, stage.verifier).await?;
    let lost = stage.claim(stage.here).await?;
    stage.claude.hold()?;
    let (result, seen) = tokio::join!(stage.run(&lost), async {
        super::models::until(|| stage.claude.calls().is_ok_and(|calls| calls.len() == 2)).await?;
        stage.expire(&lost).await?;
        stage.claude.release()
    });
    seen?;
    assert!(!matches!(result?, super::super::Completion::Accepted(..)));
    let answered = std::fs::read_to_string(stage.claude.saved("c1"))?;
    assert!(answered.contains("kiwi"), "the lost answer had the marker");

    let job = stage.claim(stage.here).await?;
    sqlx::query("UPDATE state.session_resource_pause SET until_at=now()")
        .execute(stage.db.pool())
        .await?;
    let done = stage.run(&job).await?;
    assert!(
        matches!(done, super::super::Completion::Accepted("intervention", _)),
        "{done:?}"
    );
    let said = stage.claude.calls()?;
    assert_eq!((&*said[1].from, &*said[2].from), ("c0", "c0"));
    assert!(said.iter().all(|s| !s.input.contains("kiwi")));
    let state = stage.snapshot().await?;
    assert!(!state.to_string().contains("kiwi"), "{state}");
    let note: String = sqlx::query_scalar("SELECT payload_text FROM steering.interventions")
        .fetch_one(stage.db.pool())
        .await?;
    assert!(!note.contains("kiwi"), "{note}");
    let counts = [
        stage
            .count("SELECT count(*) FROM state.steering_output")
            .await?,
        stage
            .count("SELECT count(*) FROM state.actor_checkpoints WHERE input_done")
            .await?,
        stage
            .count(
                "SELECT count(*) FROM state.session_inputs
                  WHERE event='response' AND completed_at IS NOT NULL",
            )
            .await?,
    ];
    assert_eq!(counts, [1, 2, 2]);
    let calls: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT fence,count(*) FROM state.session_calls WHERE input_id=$1 GROUP BY 1 ORDER BY 1",
    )
    .bind(job.item)
    .fetch_all(stage.db.pool())
    .await?;
    assert_eq!(calls, [(lost.claim.fence, 1), (job.claim.fence, 3)]);
    stage.cleanup().await
}
