use std::collections::HashMap;

use serde_json::Value;

use super::super::*;
use super::fixture::{Calls, Session, Stage, Turn, bash};

struct Work {
    turn: Turn,
    calls: Vec<i64>,
    late_request: i64,
    late_result: i64,
}

fn commands(from: usize, count: usize) -> Calls {
    Calls {
        name: "Bash",
        operation: "execute",
        targets: (from..from + count)
            .map(|n| format!("command-{n} {}", "x".repeat(110)))
            .collect(),
    }
}

async fn long_turn(stage: &Stage, session: Session) -> anyhow::Result<Work> {
    let mut calls = Vec::new();
    let reads = Calls {
        name: "Read",
        operation: "read",
        targets: (0..520).map(|n| format!("file-{n}")).collect(),
    };
    let first = stage.reserve().await?;
    stage.request(session, first, "Please go on.").await?;
    calls.extend(stage.calls(session, first, &reads).await?);
    let late_request = stage.reserve().await?;
    for (from, count) in [(0, 60), (60, 30), (90, 30)] {
        let request = stage.reserve().await?;
        stage.request(session, request, "Please go on.").await?;
        let made = stage
            .calls(session, request, &commands(from, count))
            .await?;
        calls.extend(made);
    }
    let last = stage.reserve().await?;
    stage.request(session, last, "Please go on.").await?;
    stage.results(session, &calls, last).await?;
    let late_result = stage.calls(session, last, &bash(&["slow-result"])).await?[0];
    let turn = stage.close(session, (first, last), "It is done.").await?;
    Ok(Work {
        turn,
        calls,
        late_request,
        late_result,
    })
}

fn trajectory(request: &Value) -> &str {
    request["state"]["evidence"]["trajectory"]
        .as_str()
        .unwrap_or_default()
}

fn folded_reads(text: &str) -> usize {
    text.lines()
        .filter(|line| line.contains("no-op read(s)"))
        .filter_map(|line| line.split_whitespace().nth(1)?.parse::<usize>().ok())
        .sum()
}

fn commands_in<'t>(portions: &[&'t str]) -> HashMap<&'t str, usize> {
    let mut seen = HashMap::new();
    for text in portions {
        assert!(text.len() <= 8_000);
        for word in text
            .split_whitespace()
            .filter(|w| w.starts_with("`command-"))
        {
            *seen.entry(word).or_default() += 1;
        }
    }
    seen
}

#[tokio::test]
async fn every_tool_call_is_read_once_across_portions() -> anyhow::Result<()> {
    let stage = Stage::new().await?;
    let there = stage.another_machine().await?;
    let session = stage.session(&["It ships."]).await?;
    let mut work = long_turn(&stage, session).await?;

    stage.queue(session, work.turn, stage.verifier).await?;
    let lost = stage.claim(stage.here).await?;
    stage.jev.hold_from(3);
    tokio::select! {
        done = stage.run(&lost) => anyhow::bail!("the held run ended: {done:?}"),
        held = stage.jev.wait_for(3) => held?,
    }
    assert_eq!(stage.saved(&lost).await?.version, 2);
    stage.jev.release();
    stage.expire(&lost).await?;
    let taken = stage.claim(there).await?;
    assert_eq!(taken.item, lost.item);
    let done = stage.run(&taken).await?;
    assert!(
        matches!(done, Completion::Accepted("evaluated", _)),
        "{done:?}"
    );
    let saved = stage.saved(&taken).await?;
    assert!(saved.input_done);
    assert_eq!(saved.body["later"][0]["call"], work.late_result);
    assert_eq!(saved.body["later"].as_array().map(Vec::len), Some(1));

    stage
        .request(session, work.late_request, "Please go on.")
        .await?;
    let late = stage
        .calls(session, work.late_request, &bash(&["slow-request"]))
        .await?;
    let end = stage.reserve().await?;
    stage.request(session, end, "Please go on.").await?;
    stage
        .results(session, &[late[0], work.late_result], end)
        .await?;
    let asked_before = stage.jev.asked().len();
    let next = stage.close(session, (end, end), "It is done.").await?;
    let second = stage.judge(session, next, there).await?;
    let asked = stage.jev.asked();
    assert_eq!(asked.len(), asked_before + 1);
    for slow in ["slow-request", "slow-result"] {
        let shown = |r: &Value| trajectory(r).contains(slow);
        assert!(!asked[..asked_before].iter().any(shown), "{slow} too early");
        assert!(shown(&asked[asked_before]), "{slow} missing");
    }
    assert!(!trajectory(&asked[asked_before]).contains("no result"));

    work.calls.extend([work.late_result, late[0]]);
    work.calls.sort_unstable();
    assert_eq!(work.calls.len(), 642);
    let read: Vec<i64> = sqlx::query_scalar(
        "SELECT unnest(read_calls) AS id FROM state.actor_checkpoints WHERE work_id=$1 ORDER BY id",
    )
    .bind(second.claim.id)
    .fetch_all(stage.db.pool())
    .await?;
    assert_eq!(read, work.calls);

    let accepted: Vec<&str> = asked
        .iter()
        .enumerate()
        .filter(|(n, _)| *n != 2)
        .map(|(_, request)| trajectory(request))
        .collect();
    assert_eq!(accepted.iter().map(|t| folded_reads(t)).sum::<usize>(), 520);
    let seen = commands_in(&accepted);
    assert_eq!(seen.len(), 120);
    assert!(seen.values().all(|times| *times == 1), "{seen:?}");
    let inside: i64 = stage
        .count(
            "SELECT count(*) FROM state.actor_checkpoints c
              WHERE NOT input_done AND EXISTS (SELECT 1 FROM tools.uses u
                    WHERE u.request_id=c.through_request_id AND u.ord>c.through_ord)",
        )
        .await?;
    assert!(inside > 1, "no portion ended inside a request");

    let counts = stage
        .count("SELECT count(*) FROM state.actor_checkpoints WHERE input_done")
        .await?;
    assert_eq!(counts, 2);
    let notes = "SELECT count(*) FROM steering.interventions";
    assert_eq!(stage.count(notes).await?, 0);
    let calls: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM state.session_calls WHERE input_id=$1 AND fence=$2",
    )
    .bind(lost.item)
    .bind(lost.claim.fence)
    .fetch_one(stage.db.pool())
    .await?;
    assert_eq!(calls, 3, "two accepted portions and one that was not");
    stage.cleanup().await
}

#[tokio::test]
async fn a_backlog_longer_than_one_claim_goes_on_in_the_next() -> anyhow::Result<()> {
    let stage = Stage::new().await?;
    let session = stage.session(&["It ships."]).await?;
    let turn = stage
        .turn(session, &commands(0, 400), "It is done.")
        .await?;
    stage.queue(session, turn, stage.verifier).await?;
    let first = stage.claim(stage.here).await?;
    let waited = stage.run(&first).await?;
    assert!(
        matches!(waited, Completion::Wait("more_evidence", 1)),
        "{waited:?}"
    );
    let saved = stage.saved(&first).await?;
    assert_eq!((saved.version, saved.input_done), (8, false));
    stage.expire(&first).await?;
    sqlx::query("UPDATE state.session_inputs SET due_at=now() WHERE id=$1")
        .bind(first.item)
        .execute(stage.db.pool())
        .await?;
    let second = stage.claim(stage.here).await?;
    assert_eq!((second.item, second.failures), (first.item, 0));
    let done = stage.run(&second).await?;
    assert!(
        matches!(done, Completion::Accepted("evaluated", _)),
        "{done:?}"
    );
    assert!(stage.saved(&second).await?.input_done);
    let asked = stage.jev.asked();
    let portions: Vec<&str> = asked.iter().map(trajectory).collect();
    let seen = commands_in(&portions);
    assert_eq!(seen.len(), 400);
    assert!(seen.values().all(|times| *times == 1));
    stage.cleanup().await
}
