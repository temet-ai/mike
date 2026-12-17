use super::super::*;
use super::fixture::{Calls, Stage, bash};

fn long_commands(count: usize) -> Calls {
    Calls {
        name: "Bash",
        operation: "execute",
        targets: (0..count)
            .map(|n| format!("command-{n} {}", "x".repeat(150)))
            .collect(),
    }
}

#[tokio::test]
async fn a_lost_claim_cannot_replace_a_newer_assessment() -> anyhow::Result<()> {
    let stage = Stage::new().await?;
    let there = stage.another_machine().await?;
    for calls in [bash(&["one"]), long_commands(60)] {
        let session = stage.session(&["It ships."]).await?;
        let turn = stage.turn(session, &calls, "It is done.").await?;
        stage.queue(session, turn, stage.verifier).await?;
        let lost = stage.claim(stage.here).await?;
        let first = stage.jev.asked().len() + 1;
        stage.jev.hold_from(first);
        let (late, newer) = tokio::join!(stage.run(&lost), async {
            stage.jev.wait_for(first).await?;
            stage.expire(&lost).await?;
            let taken = stage.claim(there).await?;
            stage.jev.let_past(first);
            let done = stage.run(&taken).await?;
            assert!(matches!(done, Completion::Accepted(..)), "{done:?}");
            let state = stage.snapshot().await?;
            stage.jev.release();
            Ok::<_, anyhow::Error>(state)
        });
        assert!(!matches!(late?, Completion::Accepted(..)));
        assert_eq!(stage.snapshot().await?, newer?);
    }
    stage.cleanup().await
}

#[tokio::test]
async fn an_unreadable_assessment_ends_the_attempt_without_a_question() -> anyhow::Result<()> {
    let stage = Stage::new().await?;
    let session = stage.session(&["It ships."]).await?;
    let turn = stage.turn(session, &bash(&["one"]), "It is done.").await?;
    stage.judge(session, turn, stage.here).await?;
    sqlx::query("UPDATE state.actor_checkpoints SET body='{\"items\": 7}'")
        .execute(stage.db.pool())
        .await?;
    let turn = stage.turn(session, &bash(&["two"]), "It is done.").await?;
    stage.queue(session, turn, stage.verifier).await?;
    let job = stage.claim(stage.here).await?;
    let done = stage.run(&job).await?;
    assert!(
        matches!(done, Completion::Failure("assessment_unreadable")),
        "{done:?}"
    );
    assert_eq!(stage.jev.asked().len(), 1);
    assert_eq!(stage.saved(&job).await?.version, 1);
    stage.cleanup().await
}
