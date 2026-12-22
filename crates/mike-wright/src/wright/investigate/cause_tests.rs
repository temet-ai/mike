use serde_json::{Value, json};
use uuid::Uuid;

use super::cause_fixture_tests::{Case, finding, followup, input, text_of, with};
use super::finish::NOT_LIVE;
use super::request::about_machines;
use super::thread::{REFUSED_INPUT, THREAD_INPUT};
use super::{StartRefused, claim};
use crate::mike_state::MikeState;
use crate::store::persistence::state::mike_now::MikeNowRow;
use crate::store::persistence::wright::{CausePatch, MergeOutcome, Pick, SeparateOutcome};

const A: &str = "ALPHA resource";
const B: &str = "BETA other resource";
const B_IDS: i64 = 910_000_001;

const NUMBERED: [&str; 9] = [
    "problems",
    "episodes",
    "causes",
    "findings",
    "investigations",
    "followups",
    "open_questions",
    "repairs",
    "inbox",
];

async fn number_from(case: &Case, first: i64) -> anyhow::Result<()> {
    sqlx::query(
        "SELECT setval(pg_get_serial_sequence('wright.' || name, 'id'), $1, false)
           FROM unnest($2::text[]) AS t(name)",
    )
    .bind(first)
    .bind(NUMBERED)
    .execute(case.ctx.persist.pool())
    .await?;
    Ok(())
}

async fn refused_repair(case: &Case, finding: i64, reason: &str) -> anyhow::Result<()> {
    let repair: i64 = sqlx::query_scalar(
        "INSERT INTO wright.repairs (finding_id, problem_id, owning_part, state, worktree, branch)
         SELECT id, problem_id, 'README.md', 'editing', 'w', 'b' FROM wright.findings WHERE id = $1
         RETURNING id",
    )
    .bind(finding)
    .fetch_one(case.ctx.persist.pool())
    .await?;
    sqlx::query("UPDATE wright.repairs SET state = 'refused', reason = $2 WHERE id = $1")
        .bind(repair)
        .bind(reason)
        .execute(case.ctx.persist.pool())
        .await?;
    Ok(())
}

fn once(text: &str, words: &str) {
    assert_eq!(text.matches(words).count(), 1, "`{words}` in\n{text}");
}

#[tokio::test]
async fn a_second_investigation_continues_its_own_cause() -> anyhow::Result<()> {
    let case = Case::boot().await?;
    number_from(&case, B_IDS).await?;
    case.seen(&[B]).await?;
    let b = case.problem(B).await?;
    let mut doc = with(finding("BETA"), "open_questions", json!(["BETA question"]));
    doc["followups"] = followup("BETA", "README.md");
    doc["ruled_out"] = json!(["BETA excluded"]);
    let b_finding = case.accept(b, &doc).await?;

    number_from(&case, 1).await?;
    case.seen(&[B, A]).await?;
    let a = case.problem(A).await?;
    let mut doc = with(
        finding("ALPHA"),
        "open_questions",
        json!(["ALPHA question"]),
    );
    doc["followups"] = followup("ALPHA", "README.md");
    doc["ruled_out"] = json!(["ALPHA excluded"]);
    let a_finding = case.accept(a, &doc).await?;
    assert_eq!(
        case.count("SELECT count(*) FROM wright.followups").await?,
        1
    );
    number_from(&case, B_IDS + 1_000).await?;
    refused_repair(&case, b_finding, "BETA repair").await?;
    number_from(&case, 1_000).await?;
    refused_repair(&case, a_finding, "ALPHA repair").await?;
    case.sql(
        "UPDATE wright.followups SET state = 'filed', issue_number = 44, filed_at = now()
          WHERE id >= $1",
        B_IDS,
    )
    .await?;

    let request = case.request(a).await?;
    let text = text_of(&request);
    for words in [
        "ALPHA symptom",
        "ALPHA confirmed",
        "ALPHA remedy",
        "ALPHA question",
        "ALPHA excluded",
        "ALPHA title",
        "ALPHA body",
        "ALPHA repair",
    ] {
        once(&text, words);
    }
    assert!(!text.contains("BETA"), "{text}");
    let shared = B_IDS.to_string();
    let record = input(&request, THREAD_INPUT)?;
    assert_eq!(record["live_followups"][0]["id"], B_IDS);
    assert_eq!(record["live_followups"][0]["issue_number"], 44);
    let news: Vec<&str> = record["news"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|event| event["state"].as_str())
        .collect();
    assert_eq!(news, ["filed", "refused"]);
    for line in text.lines().filter(|line| line.contains("91000")) {
        assert!(line.contains(&shared), "{line}");
        assert!(
            ["\"id\"", "\"ref_id\"", "- follow-up", "news"]
                .iter()
                .any(|place| line.contains(place)),
            "{line}"
        );
    }
    assert_eq!(request.continues, Some(a_finding));

    let merged = case
        .wright()
        .merge_wright_causes_by_operator(case.cause(a).await?, &[case.cause(b).await?])
        .await?;
    let MergeOutcome::Merged(merged) = merged else {
        anyhow::bail!("the merge did not run: {merged:?}");
    };
    let text = text_of(&case.request(a).await?);
    assert!(text.contains("BETA question") && text.contains("ALPHA question"));
    let separated = case
        .wright()
        .separate_wright_cause_merge(merged.merge_ids[0])
        .await?;
    assert!(
        matches!(separated, SeparateOutcome::Separated(_)),
        "{separated:?}"
    );
    let text = text_of(&case.request(a).await?);
    assert!(!text.contains("BETA") && text.contains("ALPHA question"));
    case.done().await
}

#[tokio::test]
async fn a_repeated_finding_joins_the_same_cause() -> anyhow::Result<()> {
    let case = Case::boot().await?;
    case.seen(&["query 17: SELECT own"]).await?;
    case.seen(&["query 17: SELECT own"]).await?;
    assert_eq!(case.count("SELECT count(*) FROM wright.causes").await?, 1);
    case.seen(&["query 17: SELECT own", "query 4: SELECT own"])
        .await?;
    assert_eq!(case.count("SELECT count(*) FROM wright.problems").await?, 2);
    assert_eq!(case.count("SELECT count(*) FROM wright.causes").await?, 1);

    let pick = case
        .wright()
        .pick_wright_problem(2)
        .await?
        .ok_or_else(|| anyhow::anyhow!("nothing was picked"))?;
    let run = case.start(pick).await?;
    let evidence = input(&run.req, "evidence.json")?;
    assert_eq!(evidence["cause"]["open_problems"], 2);
    let second = claim(&case.ctx, &run.req, Uuid::new_v4()).await;
    assert!(matches!(second, Err(StartRefused::Busy)), "{second:?}");
    let settled = case.end(&case.ctx, &run, &finding("ALPHA")).await?;
    let accepted = settled.finding_id;
    assert!(accepted.is_some(), "{:?}", settled.output);
    assert_eq!(case.wright().pick_wright_problem(2).await?, None);
    for resource in ["query 17: SELECT own", "query 4: SELECT own"] {
        let request = case.request(case.problem(resource).await?).await?;
        assert_eq!(request.continues, accepted, "{resource}");
    }
    case.done().await
}

fn asks(prefix: &str, count: usize) -> Value {
    (1..=count).map(|n| json!(format!("{prefix}{n}"))).collect()
}

async fn question_id(case: &Case, text: &str) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT id FROM wright.open_questions WHERE question = $1")
            .bind(text)
            .fetch_one(case.ctx.persist.pool())
            .await?,
    )
}

fn questions(list: &Value) -> Vec<&str> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["question"].as_str())
        .collect()
}

#[tokio::test]
async fn an_eleventh_question_is_kept_until_it_is_answered() -> anyhow::Result<()> {
    let case = Case::boot().await?;
    case.seen(&[A, B]).await?;
    let (a, b) = (case.problem(A).await?, case.problem(B).await?);
    for (prefix, count) in [("one", 5), ("two", 5), ("three", 1)] {
        let doc = with(finding("ALPHA"), "open_questions", asks(prefix, count));
        case.accept(a, &doc).await?;
    }
    case.accept(b, &with(finding("BETA"), "open_questions", asks("beta", 1)))
        .await?;
    let request = case.request(a).await?;
    let record = input(&request, THREAD_INPUT)?;
    let shown = questions(&record["open_questions"]);
    assert_eq!((shown.len(), shown[0], shown[9]), (10, "one1", "two5"));
    assert_eq!(record["more_open_questions"]["count"], 1);
    assert_eq!(
        questions(input(&request, "open_questions_1.json")?),
        ["three1"]
    );

    let answers = json!([
        {"id": question_id(&case, "one1").await?, "answer": "the retry"},
        {"id": question_id(&case, "beta1").await?, "answer": "not yours to answer"},
        {"id": 123_456_789, "answer": "never asked"},
    ]);
    let answered = case
        .accept(a, &with(finding("ALPHA"), "answered_questions", answers))
        .await?;
    let request = case.request(a).await?;
    let record = input(&request, THREAD_INPUT)?;
    let shown = questions(&record["open_questions"]);
    assert_eq!((shown.len(), shown[0], shown[9]), (10, "one2", "three1"));
    assert!(record.get("more_open_questions").is_none());
    assert_eq!(request.inputs.len(), 2);
    let rows: Vec<(String, Option<i64>)> = sqlx::query_as(
        "SELECT answer, answered_by FROM wright.open_questions WHERE answer IS NOT NULL",
    )
    .fetch_all(case.ctx.persist.pool())
    .await?;
    assert_eq!(rows, [("the retry".to_owned(), Some(answered))]);
    let other = case.request(b).await?;
    assert_eq!(
        questions(&input(&other, THREAD_INPUT)?["open_questions"]),
        ["beta1"]
    );
    case.done().await
}

async fn everything(case: &Case) -> anyhow::Result<Value> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_object(
             'findings', (SELECT jsonb_agg(x ORDER BY x.id) FROM wright.findings x),
             'runs', (SELECT jsonb_agg(x ORDER BY x.id) FROM wright.investigations x),
             'questions', (SELECT jsonb_agg(x ORDER BY x.id) FROM wright.open_questions x),
             'followups', (SELECT jsonb_agg(x ORDER BY x.id) FROM wright.followups x),
             'links', (SELECT jsonb_agg(x ORDER BY x.finding_id) FROM wright.followup_findings x),
             'threads', (SELECT jsonb_agg(x ORDER BY x.finding_id) FROM wright.provider_threads x))",
    )
    .fetch_one(case.ctx.persist.pool())
    .await?)
}

async fn machine_that_stopped(case: &Case, machine: Uuid) -> anyhow::Result<()> {
    sqlx::query(
        "WITH m AS (INSERT INTO projects.machines (machine_uuid, name)
                    VALUES ($1, $1::text) RETURNING machine_uuid)
         INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, started_at, heartbeat_at)
         SELECT machine_uuid, gen_random_uuid(), 'shared', now() - interval '1 hour',
                now() - interval '4 minutes' FROM m",
    )
    .bind(machine)
    .execute(case.ctx.persist.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn another_machine_continues_and_the_late_result_is_refused() -> anyhow::Result<()> {
    let case = Case::boot().await?;
    case.seen(&[A]).await?;
    let pick = case.problem(A).await?;
    case.accept(
        pick,
        &with(finding("ALPHA"), "open_questions", asks("q", 2)),
    )
    .await?;
    let first = case.start(pick).await?;
    first.claude_says("half way", 0.2)?;
    let machine = case
        .ctx
        .machine
        .uuid
        .ok_or_else(|| anyhow::anyhow!("the fixture has a machine"))?;
    machine_that_stopped(&case, machine).await?;

    let mut other = case.ctx.clone();
    other.machine.uuid = Some(Uuid::new_v4());
    other.machine.host = "another-test-host".to_owned();
    let second = case.launch(&other, case.request(pick).await?).await?;
    assert_eq!(second.req.resume, None);
    let (before, after) = (
        input(&first.req, THREAD_INPUT)?,
        input(&second.req, THREAD_INPUT)?,
    );
    for part in ["last_finding", "open_questions"] {
        assert_eq!(before[part], after[part], "{part}");
    }

    let held = everything(&case).await?;
    let mut late = with(finding("LATE"), "open_questions", asks("late", 1));
    late["followups"] = followup("LATE", "README.md");
    let settled = case.end(&case.ctx, &first, &late).await?;
    assert_eq!(settled.output, Err(NOT_LIVE.to_owned()));
    assert_eq!(everything(&case).await?, held);

    let settled = case.end(&other, &second, &finding("SECOND")).await?;
    assert!(settled.finding_id.is_some(), "{:?}", settled.output);
    assert!(!text_of(&case.request(pick).await?).contains("LATE"));
    case.done().await
}

#[tokio::test]
async fn a_finding_is_saved_whole_or_not_at_all() -> anyhow::Result<()> {
    let case = Case::boot().await?;
    case.seen(&[A]).await?;
    let pick = case.problem(A).await?;
    sqlx::raw_sql(
        "CREATE FUNCTION wright.refuse_poison() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'this follow-up cannot be stored'; END $$;
         CREATE TRIGGER poison BEFORE INSERT ON wright.followups
         FOR EACH ROW WHEN (NEW.title = 'POISON title') EXECUTE FUNCTION wright.refuse_poison();",
    )
    .execute(case.ctx.persist.pool())
    .await?;
    let mut doc = with(finding("ALPHA"), "open_questions", asks("q", 2));
    doc["followups"] = followup("POISON", "README.md");
    let run = case.start(pick).await?;
    run.claude_says("done", 0.4)?;
    let settled = case.end(&case.ctx, &run, &doc).await?;
    assert!(
        settled
            .output
            .as_ref()
            .is_err_and(|reason| reason.contains("cannot be stored")),
        "{:?}",
        settled.output
    );
    let stored = "SELECT (SELECT count(*) FROM wright.findings)
                       + (SELECT count(*) FROM wright.open_questions)
                       + (SELECT count(*) FROM wright.followups)
                       + (SELECT count(*) FROM wright.provider_threads)";
    assert_eq!(case.count(stored).await?, 0);

    let request = case.request(pick).await?;
    let refused = input(&request, REFUSED_INPUT)?;
    assert!(
        refused["output"]
            .as_str()
            .is_some_and(|output| output.contains("ALPHA confirmed"))
    );
    assert!(
        refused["why"]
            .as_str()
            .is_some_and(|why| why.contains("cannot be stored"))
    );
    assert!(request.brief.contains("did not accept it"));
    assert_eq!(request.continues, None);

    doc["followups"] = json!([]);
    case.accept(pick, &doc).await?;
    assert_eq!(case.count(stored).await?, 4);
    assert!(input(&case.request(pick).await?, REFUSED_INPUT).is_err());
    let cost: Vec<Option<f64>> =
        sqlx::query_scalar("SELECT cost_usd FROM wright.investigations ORDER BY id")
            .fetch_all(case.ctx.persist.pool())
            .await?;
    assert_eq!(cost, [Some(0.4), Some(0.5)]);
    case.done().await
}

#[tokio::test]
async fn a_failed_cause_waits_and_the_next_one_runs() -> anyhow::Result<()> {
    let case = Case::boot().await?;
    case.seen(&[A, B]).await?;
    let (a, b) = (case.problem(A).await?, case.problem(B).await?);
    let pinned = CausePatch {
        pinned: Some(true),
        ..CausePatch::default()
    };
    case.wright()
        .patch_wright_cause(case.cause(a).await?, &pinned)
        .await?;
    let next = async || -> anyhow::Result<Option<Pick>> {
        Ok(case.wright().pick_wright_problem(2).await?)
    };
    assert_eq!(next().await?, Some(a));
    let run = case.start(a).await?;
    let settled = case.end(&case.ctx, &run, &json!({"symptom": ""})).await?;
    assert!(settled.output.is_err());
    assert_eq!(next().await?, Some(b), "the failed cause waits");

    let later = "UPDATE wright.investigations SET ended_at = now() - interval '29 minutes'
                  WHERE id = $1";
    case.sql(later, run.id).await?;
    assert_eq!(next().await?, Some(b));
    let due = "UPDATE wright.investigations SET ended_at = now() - interval '31 minutes'
                WHERE id = $1";
    case.sql(due, run.id).await?;
    assert_eq!(next().await?, Some(a));
    let run = case.start(a).await?;
    case.end(&case.ctx, &run, &json!({"symptom": ""})).await?;
    case.sql(due, run.id).await?;
    assert_eq!(next().await?, Some(b), "two attempts are the limit");
    case.done().await
}

#[test]
fn a_request_tells_the_machine_of_the_problem_from_the_one_that_runs() {
    let (holder, other) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let mut row = MikeNowRow::for_tests(holder);
    row.up = false;
    row.build_sha = Some("abc".to_owned());
    let state = MikeState {
        machines: vec![row],
        ..MikeState::default()
    };
    let about = about_machines(
        &json!({"holder_machine": holder, "machines": [other, "not a machine"]}),
        &state,
    );
    assert_eq!(about[0]["machine_uuid"], json!(holder));
    assert_eq!(about[0]["up"], false);
    assert_eq!(about[0]["build_sha"], "abc");
    assert_eq!(about[1]["machine_uuid"], json!(other));
    assert_eq!(about[1]["up"], Value::Null);
    assert_eq!(about_machines(&json!({"n": 1}), &state), json!([]));
}
