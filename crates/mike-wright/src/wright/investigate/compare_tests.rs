use serde_json::{Value, json};

use super::cause_fixture_tests::{Case, finding, followup, input, text_of, with};
use super::compare::{COMPARE_INPUT, MAX_FAILURES, validate};
use crate::store::persistence::wright::Pick;

const A: &str = "ALPHA resource";
const B: &str = "BETA other resource";
const C: &str = "GAMMA third resource entirely";

fn ids(list: &Value, key: &str) -> Vec<i64> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item[key].as_i64())
        .collect()
}

async fn uncompared(case: &Case) -> anyhow::Result<i64> {
    case.count("SELECT count(*) FROM wright.findings WHERE compared_at IS NULL")
        .await
}

async fn compares(case: &Case, doc: &Value) -> anyhow::Result<bool> {
    let request = case
        .comparison()
        .await?
        .ok_or_else(|| anyhow::anyhow!("nothing to compare"))?;
    let run = case.launch(&case.ctx, request).await?;
    run.claude_says("compared", 0.1)?;
    let settled = case.end(&case.ctx, &run, doc).await?;
    assert!(!run.dir.projects.exists(), "its conversation is deleted");
    Ok(settled.output.is_ok())
}

#[tokio::test]
async fn causes_are_compared_outside_the_investigation() -> anyhow::Result<()> {
    let case = Case::boot().await?;
    case.seen(&[A, B, C]).await?;
    let (a, b, c) = (
        case.problem(A).await?,
        case.problem(B).await?,
        case.problem(C).await?,
    );
    let asked = text_of(&case.request(a).await?);
    assert!(!asked.contains("BETA") && !asked.contains("GAMMA"));
    let accepted = case.accept(a, &finding("ALPHA")).await?;
    assert_eq!(uncompared(&case).await?, 1);

    let request = case
        .comparison()
        .await?
        .ok_or_else(|| anyhow::anyhow!("nothing to compare"))?;
    assert_eq!(
        (request.compares, request.problem_id),
        (Some(accepted), None)
    );
    let offered = input(&request, COMPARE_INPUT)?;
    let (cause_b, cause_c) = (case.cause(b).await?, case.cause(c).await?);
    let mut waiting = ids(&offered["causes"], "cause_id");
    waiting.sort_unstable();
    assert_eq!(waiting, [cause_b, cause_c]);
    assert_eq!(offered["finding"]["confirmed_cause"], "ALPHA confirmed");
    assert!(compares(&case, &json!({"same_cause_as": [cause_b, 987_654_321]})).await?);

    assert_eq!(case.cause(b).await?, case.cause(a).await?);
    assert_eq!(case.cause(c).await?, cause_c);
    assert_eq!(uncompared(&case).await?, 0);
    assert_eq!(case.comparison().await?.map(|_| ()), None);
    assert_eq!(case.wright().pick_wright_problem(2).await?, Some(c));
    case.done().await
}

#[tokio::test]
async fn a_comparison_that_fails_twice_merges_nothing_and_leaves_the_finding() -> anyhow::Result<()>
{
    let case = Case::boot().await?;
    case.seen(&[A, B]).await?;
    let (a, b) = (case.problem(A).await?, case.problem(B).await?);
    case.accept(a, &finding("ALPHA")).await?;
    for _ in 0..MAX_FAILURES {
        assert!(!compares(&case, &json!({"same_cause_as": "all"})).await?);
        assert_eq!(uncompared(&case).await?, 1);
    }
    assert_eq!(case.comparison().await?.map(|_| ()), None);
    assert_eq!(uncompared(&case).await?, 0);
    assert_ne!(case.cause(a).await?, case.cause(b).await?);
    assert_eq!(case.count("SELECT count(*) FROM wright.findings").await?, 1);
    assert_eq!(case.wright().pick_wright_problem(2).await?, Some(b));
    case.done().await
}

#[tokio::test]
async fn a_finding_without_a_confirmed_cause_or_a_new_followup_is_only_stamped()
-> anyhow::Result<()> {
    let case = Case::boot().await?;
    case.seen(&[A, B]).await?;
    let mut doc = with(finding("ALPHA"), "cause_established", json!(false));
    doc["confirmed_cause"] = Value::Null;
    case.accept(case.problem(A).await?, &doc).await?;
    assert_eq!(case.comparison().await?.map(|_| ()), None);
    assert_eq!(uncompared(&case).await?, 0);
    case.done().await
}

async fn linked(case: &Case, finding: i64) -> anyhow::Result<Vec<(i64, Option<String>)>> {
    Ok(sqlx::query_as(
        "SELECT followup_id, title FROM wright.followup_findings WHERE finding_id = $1
          ORDER BY followup_id",
    )
    .bind(finding)
    .fetch_all(case.ctx.persist.pool())
    .await?)
}

#[tokio::test]
async fn an_unfiled_followup_joins_the_older_one_and_a_filed_one_stays() -> anyhow::Result<()> {
    let case = Case::boot().await?;
    case.seen(&[A, B]).await?;
    let (a, b): (Pick, Pick) = (case.problem(A).await?, case.problem(B).await?);
    let older = case
        .accept(
            a,
            &with(
                finding("ALPHA"),
                "followups",
                followup("ALPHA", "README.md"),
            ),
        )
        .await?;
    let older = linked(&case, older).await?[0].0;
    assert!(compares(&case, &json!({})).await?);
    let newer = case
        .accept(
            b,
            &with(finding("BETA"), "followups", followup("BETA", "crates/sub")),
        )
        .await?;
    let own = linked(&case, newer).await?[0].0;
    assert_ne!(own, older);

    let request = case
        .comparison()
        .await?
        .ok_or_else(|| anyhow::anyhow!("nothing to compare"))?;
    let offered = input(&request, COMPARE_INPUT)?;
    assert_eq!(ids(&offered["added_followups"], "id"), [own]);
    assert_eq!(ids(&offered["other_followups"], "id"), [older]);
    let swapped = json!({"same_followups": [
        {"id": older, "same_as": own},
        {"id": own, "same_as": older},
    ]});
    assert!(compares(&case, &swapped).await?);
    assert_eq!(
        linked(&case, newer).await?,
        [(older, Some("BETA title".to_owned()))]
    );
    assert_eq!(
        case.count("SELECT count(*) FROM wright.followups").await?,
        1
    );
    case.done().await
}

#[test]
fn a_comparison_with_other_fields_is_refused() {
    let refused = validate(br#"{"same_cause_as": [1], "finding": {}}"#);
    assert!(refused.is_err_and(|reason| reason.contains("unknown field")));
    let read = validate(br#"{"same_cause_as": [9, 4, 9]}"#);
    assert_eq!(read.map(|found| found.same_causes), Ok(vec![4, 9]));
}
