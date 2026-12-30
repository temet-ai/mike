use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};
use uuid::Uuid;

use super::fixtures::{ATTEMPT, asks, stage};
use super::{ByRule, by_default};
use crate::llm::decisions::Answer;
use crate::llm::decisions::record::DecisionSubject;

const POINT: &str = "log_group";
const VARIANT: &str = "log_group_template_v1";
const SAME: &str = "same";
const RULE_TAKES: Duration = Duration::from_millis(3);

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

#[test]
fn revision_is_known_only_for_the_questions_a_rule_answers() {
    let today = Some("rule/default@1".to_owned());
    assert_eq!(by_default::revision(POINT, VARIANT, SAME), today);
    let of_search = |axis| by_default::revision("search_grade", "search_grade_v1", axis);
    assert_eq!(of_search("used_result"), today);
    assert_eq!(of_search("result_*"), None, "a model grades these");
}

#[tokio::test]
async fn a_default_answer_is_stored_with_the_time_that_was_measured() -> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let state = json!({
        "pair": Uuid::new_v4().to_string(),
        "_learning": { SAME: { "signal": 0.9 } },
    });
    let asked = stage.decider(POINT).answer_by_default(
        VARIANT,
        (&state, &asks(&[SAME])),
        &DecisionSubject::default(),
        kept_apart,
    );
    super::settled(&stage.persist).await;
    let id = asked
        .attempt_id
        .ok_or_else(|| anyhow::anyhow!("no attempt"))?;
    let row = stage.row(ATTEMPT, id).await?;
    let elapsed = row["timing"]["elapsed_us"].as_u64().unwrap_or_default();
    assert!(u128::from(elapsed) >= RULE_TAKES.as_micros(), "{row}");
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
