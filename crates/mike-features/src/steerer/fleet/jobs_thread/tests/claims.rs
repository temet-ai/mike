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
