use std::cell::Cell;
use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};
use uuid::Uuid;

use super::fixtures::{ATTEMPT, Stage, asks, stage};
use super::{AnsweredHere, ByRule, by_default};
use crate::llm::decisions::Answer;
use crate::llm::decisions::learning::cutoffs::Cutoffs;
use crate::llm::decisions::learning::made_up_cases::alone_with_the_models_in_force_now;
use crate::llm::decisions::learning::model::{Input, Kind, Model};
use crate::llm::decisions::learning::served::{Served, put_in_force};
use crate::llm::decisions::learning::version;
use crate::llm::decisions::record::DecisionSubject;

const POINT: &str = "log_group";
const VARIANT: &str = "log_group_template_v1";
const SAME: &str = "same";
const RULE_TAKES: Duration = Duration::from_millis(3);

fn yes_from_a_half() -> Served {
    let model = Model {
        kind: Kind::YesNo,
        inputs: vec![Input {
            name: "signal".to_owned(),
            always: true,
            low: 0.0,
            high: 1.0,
            spread: 1.0,
        }],
        answers: Vec::new(),
        weights: vec![vec![40.0]],
        base: vec![-20.0],
        temperature: 1.0,
        decides_from: 0.9,
        cutoffs: Cutoffs::none_needed(),
    };
    Served {
        point: POINT.to_owned(),
        variant: VARIANT.to_owned(),
        axis: SAME.to_owned(),
        artifact_id: 7,
        digest: model.digest(),
        model,
        cutoffs_now: Some(Cutoffs::none_needed()),
        whole_call: false,
    }
}

fn kept_apart() -> ByRule {
    std::thread::sleep(RULE_TAKES);
    let apart = Answer::Noul {
        noul: 0.0,
        confidence: None,
    };
    ByRule {
        rule: "kept_apart",
        answers: BTreeMap::from([(SAME.to_owned(), apart)]),
    }
}

fn with_only(
    models: Vec<Served>,
    test: impl Future<Output = anyhow::Result<()>>,
) -> anyhow::Result<()> {
    let _alone = alone_with_the_models_in_force_now();
    put_in_force(models);
    let ended = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(test);
    put_in_force(Vec::new());
    ended
}

async fn answered(stage: &Stage, signal: f64) -> anyhow::Result<(AnsweredHere, Value)> {
    let state = json!({
        "pair": Uuid::new_v4().to_string(),
        "_learning": { SAME: { "signal": signal } },
    });
    let questions = asks(&[SAME]);
    let decider = stage.decider(POINT);
    let here = decider.answer_here(VARIANT, (&state, &questions), kept_apart);
    let subject = DecisionSubject::default();
    let asked = decider.record_here(VARIANT, (&state, &questions), &subject, &here);
    super::settled(&stage.persist).await;
    let id = asked
        .attempt_id
        .ok_or_else(|| anyhow::anyhow!("no attempt"))?;
    Ok((here, stage.row(ATTEMPT, id).await?))
}

fn times(row: &Value) -> [u64; 3] {
    ["lookup_us", "fallback_us", "elapsed_us"]
        .map(|name| row["timing"][name].as_u64().unwrap_or(u64::MAX))
}

#[test]
fn revision_is_known_only_for_the_questions_a_rule_answers() {
    let _alone = alone_with_the_models_in_force_now();
    put_in_force(Vec::new());
    let today = Some("rule/default@1".to_owned());
    assert_eq!(by_default::revision(POINT, VARIANT, SAME), today);
    let of_search = |axis| by_default::revision("search_grade", "search_grade_v1", axis);
    assert_eq!(of_search("used_result"), today);
    assert_eq!(of_search("result_*"), None, "a model grades these");
    put_in_force(vec![yes_from_a_half()]);
    let fitted = version(POINT, VARIANT).unwrap_or_default();
    assert!(!fitted.is_empty());
    assert_eq!(
        by_default::revision(POINT, VARIANT, SAME),
        Some(format!("rule/default@1+{fitted}"))
    );
    put_in_force(Vec::new());
}

#[test]
fn a_default_answer_is_stored_with_the_times_that_were_measured() -> anyhow::Result<()> {
    with_only(Vec::new(), stored_with_its_times())
}

async fn stored_with_its_times() -> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let (here, row) = answered(&stage, 0.9).await?;
    assert!(here.is_by_default() && here.fit(SAME).is_none());
    let [lookup, fallback, elapsed] = times(&row);
    assert!(u128::from(fallback) >= RULE_TAKES.as_micros(), "{row}");
    assert!(lookup + fallback <= elapsed + 1, "{row}");
    assert_eq!(
        (&row["timing"]["decided"], &row["timing"]["remaining"]),
        (&json!(0), &json!(1))
    );
    assert_eq!(row["took_ms"], json!(elapsed / 1_000));
    assert_eq!(
        (&row["deadline_ms"], &row["record_id"]),
        (&Value::Null, &Value::Null)
    );
    assert_eq!(
        (&row["origin"], &row["eligibility"]),
        (&json!("rule"), &json!("eligible"))
    );
    assert_eq!(row["answerer"], json!("rule/kept_apart"));
    assert_eq!(row["answerer_revision"], json!("rule/default@1"));
    assert_eq!(row["answers"][SAME]["method"], json!("rule"));
    Ok(())
}

#[test]
fn a_fit_that_does_not_decide_is_kept_beside_the_rule() -> anyhow::Result<()> {
    with_only(vec![yes_from_a_half()], answered_beside_the_rule())
}

async fn answered_beside_the_rule() -> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let revision = json!(by_default::revision(POINT, VARIANT, SAME));

    let (here, row) = answered(&stage, 1.0).await?;
    assert!(!here.is_by_default());
    let [_, fallback, elapsed] = times(&row);
    assert!(fallback == 0 && elapsed > 0, "{row}");
    assert_eq!(row["timing"]["decided"], json!(1));
    assert_eq!(row["origin"], json!("fresh"));
    assert_eq!(row["answerer_revision"], revision);
    assert_eq!(row["answers"][SAME]["artifact_id"], json!(7));

    let (here, row) = answered(&stage, 0.52).await?;
    assert!(here.is_by_default());
    assert!(here.fit(SAME).is_some_and(|fit| !fit.decides));
    assert_eq!(row["origin"], json!("rule"));
    assert_eq!(row["answerer_revision"], revision, "the same answerer");
    let methods: Vec<(String, bool)> = sqlx::query_as(
        "SELECT method, decides FROM decisions.attempt_answers
          WHERE attempt_id = ($1 ->> 'id')::uuid ORDER BY method",
    )
    .bind(&row)
    .fetch_all(stage.persist.pool())
    .await?;
    assert_eq!(
        methods,
        [("learned".to_owned(), false), ("rule".to_owned(), true)]
    );
    Ok(())
}

#[test]
fn a_fit_that_decides_leaves_the_rule_unasked() -> anyhow::Result<()> {
    with_only(vec![yes_from_a_half()], async {
        let Some(stage) = stage().await? else {
            return Ok(());
        };
        let was_asked = Cell::new(false);
        let sure = json!({ "_learning": { SAME: { "signal": 1.0 } } });
        stage
            .decider(POINT)
            .answer_here(VARIANT, (&sure, &asks(&[SAME])), || {
                was_asked.set(true);
                kept_apart()
            });
        assert!(!was_asked.get());
        Ok(())
    })
}
