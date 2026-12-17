use super::fixture::{Stage, bash, item, questions};

#[tokio::test]
async fn interleaved_sessions_resume_their_own_assessment() -> anyhow::Result<()> {
    let stage = Stage::new().await?;
    stage.change_verifier(|steerer| steerer.params.confidence_threshold = 2.0);
    stage.jev.finished(0.9);
    let a = stage.session(&["Alpha ships."]).await?;
    let b = stage.session(&["Beta ships."]).await?;
    let first = stage
        .turn(a, &bash(&["alpha-1", "alpha-2"]), "Alpha one is done.")
        .await?;
    let mine = stage.judge(a, first, stage.here).await?;
    stage.jev.says("Alpha ships.", "missing", 0.71);
    stage.queue(a, first, stage.second).await?;
    let other = stage.claim(stage.here).await?;
    stage.run(&other).await?;
    let beta = stage
        .turn(b, &bash(&["beta-1"]), "Beta one is done.")
        .await?;
    stage.judge(b, beta, stage.here).await?;
    let next = stage
        .turn(a, &bash(&["alpha-3", "alpha-4"]), "Alpha two is done.")
        .await?;
    let again = stage.judge(a, next, stage.here).await?;

    assert_eq!(again.claim.id, mine.claim.id);
    assert_ne!(again.claim.id, other.claim.id);
    assert_eq!(stage.saved(&again).await?.version, 2);
    assert_eq!(stage.saved(&other).await?.version, 1);

    let asked = stage.jev.asked();
    let last = asked.last().ok_or_else(|| anyhow::anyhow!("no request"))?;
    let so_far = &last["state"]["criteria"]["criterion_0"]["so_far"];
    assert_eq!(so_far["status"], "missing");
    assert_eq!(so_far["turn"], first.id);
    let saved = stage.saved(&again).await?.body;
    assert_eq!(item(&saved, "Alpha ships.")["turn_id"], next.id);

    let said = stage.claude.calls()?;
    let froms: Vec<&str> = said.iter().map(|s| s.from.as_str()).collect();
    assert_eq!(froms, ["", "", "", "c0"]);
    let heard = &said[3].input;
    for text in [&last.to_string(), heard] {
        for new in ["alpha-3", "alpha-4"] {
            assert_eq!(text.matches(new).count(), 1, "{new} in {text}");
        }
        for old in ["alpha-1", "alpha-2", "beta", "Beta", "0.71"] {
            assert!(!text.contains(old), "{old} in {text}");
        }
    }
    assert!(heard.contains("Assessment so far (version 1)"), "{heard}");
    stage.cleanup().await
}

#[tokio::test]
async fn a_settled_criterion_is_asked_again_only_after_a_correction() -> anyhow::Result<()> {
    let stage = Stage::new().await?;
    stage.jev.says("It ships.", "done", 0.9);
    let session = stage.session(&["It ships.", "It is tested."]).await?;
    for _ in 0..3 {
        let turn = stage.turn(session, &bash(&["step"]), "It is done.").await?;
        stage.judge(session, turn, stage.here).await?;
    }
    stage
        .ask(session, "correction", "No, that is not what I asked for.")
        .await?;
    let turn = stage.turn(session, &bash(&["step"]), "It is done.").await?;
    let job = stage.judge(session, turn, stage.here).await?;

    let asked = stage.jev.asked();
    let sets: Vec<Vec<&str>> = asked.iter().map(questions).collect();
    let both = vec!["It ships.", "It is tested."];
    let open = vec!["It is tested."];
    assert_eq!(sets, [both.clone(), open.clone(), open, both]);
    let reason = &asked[3]["state"]["criteria"]["criterion_0"]["so_far"]["opened_again"];
    assert_eq!(reason, "operator_correction");
    let saved = stage.saved(&job).await?;
    let recorded = &item(&saved.body, "It ships.")["opened_again"];
    assert_eq!(recorded["because"], "operator_correction");
    assert_eq!(recorded["input"], job.item);
    stage.cleanup().await
}

#[tokio::test]
async fn an_assessment_survives_a_restart_and_another_machine() -> anyhow::Result<()> {
    let stage = Stage::new().await?;
    stage
        .claude
        .says(false, &[("It ships.", "not_done", "req 1")])?;
    let session = stage.session(&[]).await?;
    let turn = stage.turn(session, &bash(&["one"]), "It is done.").await?;
    stage.judge(session, turn, stage.here).await?;

    let turn = stage.turn(session, &bash(&["two"]), "It is done.").await?;
    stage.queue(session, turn, stage.verifier).await?;
    let lost = stage.claim(stage.here).await?;
    stage.expire(&lost).await?;
    let there = stage.another_machine().await?;
    let taken = stage.claim(there).await?;
    assert_eq!(taken.item, lost.item);
    stage.run(&taken).await?;
    let moved = stage.saved(&taken).await?;
    assert_eq!(moved.version, 2);

    stage.change_verifier(|steerer| steerer.model = "claude/opus".to_owned());
    let turn = stage
        .turn(session, &bash(&["three"]), "It is done.")
        .await?;
    let third = stage.judge(session, turn, there).await?;
    let saved = stage.saved(&third).await?;
    assert_eq!(saved.version, 3);
    assert_eq!(saved.body["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(item(&saved.body, "It ships.")["status"], "missing");
    let why = |row: &crate::store::persistence::scoped_work::checkpoints::Checkpoint| {
        row.body["written"]["started"].clone()
    };
    assert_eq!(why(&moved), "other_machine");
    assert_eq!(why(&saved), "other_model");
    for said in &stage.claude.calls()?[1..] {
        assert_eq!(said.from, "");
        assert!(said.input.contains("Assessment so far"), "{}", said.input);
        assert!(said.input.contains("1. It ships."), "{}", said.input);
    }
    stage.cleanup().await
}

#[tokio::test]
async fn a_late_input_behind_the_assessment_makes_no_call() -> anyhow::Result<()> {
    let stage = Stage::new().await?;
    let session = stage.session(&["It ships."]).await?;
    let early = stage.turn(session, &bash(&["one"]), "It is done.").await?;
    let late = stage.turn(session, &bash(&["two"]), "It is done.").await?;
    let job = stage.judge(session, late, stage.here).await?;
    let behind = stage.judge(session, early, stage.here).await?;
    assert_eq!(stage.jev.asked().len(), 1);
    assert_eq!(stage.saved(&job).await?.version, 1);
    let reason: String = sqlx::query_scalar(
        "SELECT verdict_json->>'abstention' FROM steering.evaluations WHERE session_input_id=$1",
    )
    .bind(behind.item)
    .fetch_one(stage.db.pool())
    .await?;
    assert_eq!(reason, "already_assessed");
    stage.cleanup().await
}

#[tokio::test]
async fn a_replay_rebuilds_the_message_from_the_assessment_of_that_time() -> anyhow::Result<()> {
    use crate::steerer::fleet::replay::as_of::assemble;
    use crate::steerer::fleet::{ReplayItem, VerifierInputBudget, load_replay_steerer};
    let stage = Stage::new().await?;
    stage
        .claude
        .says(false, &[("It ships.", "not_done", "req 1")])?;
    let session = stage.session(&[]).await?;
    let mut turns = Vec::new();
    for target in ["target-1", "target-2", "target-3"] {
        let turn = stage.turn(session, &bash(&[target]), "It is done.").await?;
        stage.judge(session, turn, stage.here).await?;
        turns.push(turn);
    }
    let mut replay = load_replay_steerer(&stage.db).await?;
    replay.steerer.uuid = stage.verifier;
    let item = ReplayItem {
        turn_id: turns[1].id,
        trigger_request_id: turns[1].judged,
    };
    let rebuilt = assemble(&stage.db, &item, &replay, VerifierInputBudget::V1).await?;
    let sent = &stage.claude.calls()?[1];
    assert_eq!(sent.from, "c0");
    let digest = |text: &str| {
        let from = text.find("Trajectory digest").unwrap_or(text.len());
        let to = text.find("Populate `checklist`").unwrap_or(text.len());
        text.get(from..to).unwrap_or_default().to_owned()
    };
    let continued = rebuilt.continued_message.unwrap_or_default();
    assert!(digest(&continued).contains("target-2"), "{continued}");
    assert_eq!(digest(&continued), digest(&sent.input));
    assert!(
        rebuilt
            .user_message
            .contains("Assessment so far (version 1)")
    );
    stage.cleanup().await
}
