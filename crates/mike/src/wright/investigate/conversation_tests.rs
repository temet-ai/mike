use chrono::{Duration, Utc};
use serde_json::json;
use uuid::Uuid;

use super::cause_fixture_tests::{Case, MODEL, Run, finding, text_of, with};
use super::conversation_file::{
    Here, MAX_CONTEXT_TOKENS, Purpose, choose, delete_expired, forget, last_request,
    reason_to_start_again, why_not_continued,
};
use super::finish::NOT_LIVE;
use super::launch::claude_args;
use super::{EngineerContext, RunRequest};
use crate::store::persistence::wright::{MergeOutcome, Pick, ProviderThread};

const A: &str = "ALPHA resource";
const B: &str = "BETA other resource";
const MARKER: &str = "NEVER-ACCEPTED";

fn args(run: &Run) -> Vec<String> {
    claude_args(&run.req, run.session)
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

async fn continues(ctx: &EngineerContext, req: &RunRequest) -> bool {
    choose(ctx, req).await.is_some()
}

async fn changed(case: &Case, finding: i64, set: &'static str) -> anyhow::Result<bool> {
    let request = case.request(case.problem(A).await?).await?;
    let held: ProviderThread = case
        .web()
        .wright_provider_thread(finding)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no conversation was kept"))?;
    case.sql(set, finding).await?;
    let found = continues(&case.ctx, &request).await;
    sqlx::query(
        "UPDATE wright.provider_threads
            SET last_request_at = $2, context_tokens = $3, program = $4 WHERE finding_id = $1",
    )
    .bind(finding)
    .bind(held.last_request_at)
    .bind(held.context_tokens)
    .bind(held.program)
    .execute(case.ctx.persist.pool())
    .await?;
    Ok(found)
}

#[tokio::test]
async fn an_accepted_conversation_is_continued_and_any_other_is_not() -> anyhow::Result<()> {
    let case = Case::boot().await?;
    case.seen(&[A, B]).await?;
    let a = case.problem(A).await?;
    let accepted = case.accept(a, &finding("ALPHA")).await?;
    let request = case.request(a).await?;
    let resume = choose(&case.ctx, &request)
        .await
        .ok_or_else(|| anyhow::anyhow!("the accepted conversation was not continued"))?;
    assert_eq!(
        (resume.finding_id, resume.model.as_str(), resume.total_usd),
        (accepted, MODEL, Some(0.5))
    );

    let mut elsewhere = case.ctx.clone();
    elsewhere.machine.uuid = Some(Uuid::new_v4());
    assert!(!continues(&elsewhere, &request).await);
    let root = case.start_root_cause(a, 7).await?;
    assert_eq!(root.continues, Some(accepted));
    assert!(!continues(&case.ctx, &root).await, "another purpose");
    for (why, set) in [
        (
            "an hour later",
            "UPDATE wright.provider_threads SET last_request_at = now() - interval '1 hour'
              WHERE finding_id = $1",
        ),
        (
            "over the budget",
            "UPDATE wright.provider_threads SET context_tokens = 400001 WHERE finding_id = $1",
        ),
        (
            "another Claude Code",
            "UPDATE wright.provider_threads SET program = 'older' WHERE finding_id = $1",
        ),
    ] {
        assert!(!changed(&case, accepted, set).await?, "{why}");
        assert!(continues(&case.ctx, &request).await, "after `{why}`");
    }

    let run = case.start(a).await?;
    let given = args(&run);
    let place = given.iter().position(|arg| arg == "--resume");
    let resumed = resume.session.to_string();
    assert_eq!(
        place.map(|at| given[at..at + 5].to_vec()),
        Some(
            ["--resume", &resumed, "--fork-session", "--model", MODEL]
                .map(str::to_owned)
                .to_vec()
        )
    );
    let copy = run
        .conversation()
        .with_file_name(format!("{resumed}.jsonl"));
    assert!(std::fs::read_to_string(&copy)?.contains("looked"));
    run.claude_says("and again", 0.8)?;
    let second = case
        .end(&case.ctx, &run, &finding("SECOND"))
        .await?
        .finding_id
        .ok_or_else(|| anyhow::anyhow!("the second finding was not accepted"))?;
    let (resumed_from, cost): (Option<i64>, f64) =
        sqlx::query_as("SELECT resumed_from, cost_usd FROM wright.investigations WHERE id = $1")
            .bind(run.id)
            .fetch_one(case.ctx.persist.pool())
            .await?;
    assert_eq!(resumed_from, Some(accepted));
    assert!(
        (cost - 0.3).abs() < 1e-9,
        "its own part of the total: {cost}"
    );
    assert!(!run.dir.projects.exists());

    not_found(&case, a, second).await?;
    changed_file_and_merge(&case, a).await?;
    case.done().await
}

async fn not_found(case: &Case, a: Pick, finding: i64) -> anyhow::Result<()> {
    let run = case.start(a).await?;
    let resume = run
        .req
        .resume
        .clone()
        .ok_or_else(|| anyhow::anyhow!("not continued"))?;
    assert_eq!(resume.finding_id, finding);
    assert_eq!(why_not_continued(&run.dir), None);
    std::fs::write(
        &run.dir.stdout,
        json!({"api_error_status": 400, "result": "Prompt is too long: 1 > 0"}).to_string(),
    )?;
    assert_eq!(why_not_continued(&run.dir), Some("too_long"));
    std::fs::write(
        &run.dir.stderr,
        format!("No conversation found with session ID: {}", resume.session),
    )?;
    assert_eq!(why_not_continued(&run.dir), Some("not_found"));
    forget(&case.ctx, run.id, &resume, "not_found").await;
    assert!(!continues(&case.ctx, &run.req).await);
    let lost: (Option<String>, Option<i64>) = sqlx::query_as(
        "SELECT t.drop_reason, i.resumed_from
           FROM wright.provider_threads t, wright.investigations i
          WHERE t.finding_id = $1 AND i.id = $2",
    )
    .bind(finding)
    .bind(run.id)
    .fetch_one(case.ctx.persist.pool())
    .await?;
    assert_eq!(lost, (Some("not_found".to_owned()), None));
    let settled = case.end(&case.ctx, &run, &json!({})).await?;
    assert!(settled.output.is_err());
    Ok(())
}

async fn changed_file_and_merge(case: &Case, a: Pick) -> anyhow::Result<()> {
    let third = case.accept(a, &finding("THIRD")).await?;
    let request = case.request(a).await?;
    assert!(continues(&case.ctx, &request).await);
    let file = case
        .ctx
        .paths
        .runs
        .with_file_name("threads")
        .join(format!("{third}.jsonl"));
    let kept = std::fs::read(&file)?;
    std::fs::write(&file, [kept.as_slice(), b"{}\n"].concat())?;
    assert!(!continues(&case.ctx, &request).await, "a changed file");
    std::fs::write(&file, &kept)?;
    assert!(continues(&case.ctx, &request).await);

    merged_since(case, a).await?;
    deleted_when_old(case, third, &file).await
}

async fn merged_since(case: &Case, a: Pick) -> anyhow::Result<()> {
    let other = case.cause(case.problem(B).await?).await?;
    let merged = case
        .web()
        .merge_wright_causes_by_operator(case.cause(a).await?, &[other])
        .await?;
    assert!(matches!(merged, MergeOutcome::Merged(_)), "{merged:?}");
    assert!(
        !continues(&case.ctx, &case.request(a).await?).await,
        "causes were merged since"
    );

    Ok(())
}

async fn deleted_when_old(case: &Case, third: i64, file: &std::path::Path) -> anyhow::Result<()> {
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(file)?
        .set_modified(old)?;
    case.sql(
        "UPDATE wright.provider_threads SET last_request_at = now() - interval '1 hour'
          WHERE finding_id = $1",
        third,
    )
    .await?;
    delete_expired(
        &case.ctx.persist,
        case.ctx.machine.uuid,
        &case.ctx.paths.runs,
    )
    .await;
    assert!(!file.exists());
    let row = case.web().wright_provider_thread(third).await?;
    assert_eq!(
        row.and_then(|row| row.drop_reason).as_deref(),
        Some("expired")
    );
    Ok(())
}

#[tokio::test]
async fn an_answer_never_accepted_leaves_no_trace() -> anyhow::Result<()> {
    let case = Case::boot().await?;
    case.seen(&[A]).await?;
    let a = case.problem(A).await?;
    let first = case.accept(a, &finding("ALPHA")).await?;

    let second = case.start(a).await?;
    assert!(second.req.resume.is_some());
    second.claude_says(MARKER, 0.9)?;
    case.sql(
        "UPDATE wright.investigations
            SET state = 'reconciled', ended_at = now(), end_reason = 'the machine stopped'
          WHERE id = $1",
        second.id,
    )
    .await?;
    let doc = with(finding(MARKER), "open_questions", json!([MARKER]));
    let settled = case.end(&case.ctx, &second, &doc).await?;
    assert_eq!(settled.output, Err(NOT_LIVE.to_owned()));
    assert!(!second.dir.projects.exists());

    let third = case.start(a).await?;
    let resume = third
        .req
        .resume
        .clone()
        .ok_or_else(|| anyhow::anyhow!("the accepted conversation was not continued"))?;
    assert_eq!(resume.finding_id, first);
    let copy = third
        .conversation()
        .with_file_name(format!("{}.jsonl", resume.session));
    let conversation = std::fs::read_to_string(copy)?;
    assert!(conversation.contains("looked") && !conversation.contains(MARKER));
    assert!(!third.text().contains(MARKER), "{}", third.text());
    let stored = case
        .count(
            "SELECT count(*)
               FROM (SELECT to_jsonb(f)::text AS row FROM wright.findings f
                     UNION ALL SELECT to_jsonb(q)::text FROM wright.open_questions q
                     UNION ALL SELECT to_jsonb(i)::text FROM wright.investigations i) all_rows
              WHERE row LIKE '%NEVER-ACCEPTED%'",
        )
        .await?;
    assert_eq!(stored, 0);
    third.claude_says("new", 0.9)?;
    case.end(&case.ctx, &third, &finding("THIRD")).await?;
    let text = text_of(&case.request(a).await?);
    assert!(text.contains("THIRD symptom") && !text.contains(MARKER));
    case.done().await
}

fn kept() -> ProviderThread {
    ProviderThread {
        finding_id: 1,
        purpose: Purpose::Investigate.code().to_owned(),
        machine_uuid: Uuid::nil(),
        session_uuid: Uuid::nil(),
        program: "claude".to_owned(),
        model: MODEL.to_owned(),
        context_tokens: MAX_CONTEXT_TOKENS,
        total_usd: None,
        sha256: String::new(),
        last_request_at: Utc::now() - Duration::minutes(54),
        drop_reason: None,
        cause_changed: false,
    }
}

#[test]
fn each_reason_to_start_again_is_named() {
    let here = Here {
        machine: Some(Uuid::nil()),
        program: "claude".to_owned(),
        purpose: Some(Purpose::Investigate),
    };
    let now = Utc::now();
    let reason = |thread: &ProviderThread| reason_to_start_again(thread, &here, now);
    assert_eq!(reason(&kept()), None);
    let as_long_as_the_engineer_gets = ProviderThread {
        context_tokens: 237_294,
        ..kept()
    };
    assert_eq!(reason(&as_long_as_the_engineer_gets), None);
    let late = ProviderThread {
        last_request_at: now - Duration::minutes(55),
        ..kept()
    };
    assert_eq!(reason(&late), Some("expired"));
    let long = ProviderThread {
        context_tokens: MAX_CONTEXT_TOKENS + 1,
        ..kept()
    };
    assert_eq!(reason(&long), Some("too_long"));
    let merged = ProviderThread {
        cause_changed: true,
        ..kept()
    };
    assert_eq!(reason(&merged), Some("cause_changed"));
    let any_purpose = Here {
        purpose: None,
        ..here.clone()
    };
    let root = ProviderThread {
        purpose: Purpose::RootCause.code().to_owned(),
        ..kept()
    };
    assert_eq!(reason(&root), Some("other_purpose"));
    assert_eq!(reason_to_start_again(&root, &any_purpose, now), None);
}

#[test]
fn the_last_request_is_read_from_the_conversation() {
    let text = format!(
        "{}\n{}\n{{\"type\":\"summary\"}}\nnot json\n",
        json!({"message": {"model": "m1", "usage": {"input_tokens": 1}}, "timestamp": "2026-12-01T00:00:00Z"}),
        json!({"message": {"model": "m2", "usage": {"input_tokens": 2, "cache_read_input_tokens": 30,
               "cache_creation_input_tokens": 400, "output_tokens": 5}}, "timestamp": "2026-12-01T00:01:00Z"}),
    );
    let last = last_request(&text);
    assert_eq!(
        last.as_ref().map(|l| (l.model.as_str(), l.context_tokens)),
        Some(("m2", 437))
    );
    assert_eq!(last_request("{}\n"), None);
    let two_passes = json!({
        "timestamp": "2026-12-25T17:04:16Z",
        "message": {"model": "m", "usage": {
            "input_tokens": 4, "cache_read_input_tokens": 798_365, "output_tokens": 1_092,
            "iterations": [
                {"type": "message", "input_tokens": 2, "cache_read_input_tokens": 392_941, "output_tokens": 237},
                {"type": "message", "input_tokens": 2, "cache_read_input_tokens": 405_424, "output_tokens": 855},
            ],
        }},
    });
    assert_eq!(
        last_request(&two_passes.to_string()).map(|last| last.context_tokens),
        Some(406_281),
        "the context is the last pass, not the sum of both"
    );
}
