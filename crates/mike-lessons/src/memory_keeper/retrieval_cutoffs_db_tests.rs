use std::collections::BTreeMap;

use serde_json::{Value, json};
use sqlx::types::Json;

use super::pick::{ABOUT, ABOUT_AT, MIN_PICK, QUESTION};
use crate::lesson_proposer::skill_eval::pick::MIN_SKILL;
use crate::repeated_asks::MIN_SAME;
use crate::rerank_nightly::search_decide::MIN_RELEVANT;
use crate::semantic::tag_decide::MIN_PATTERN;
use crate::store::persistence::test_support::TestDb;

type Cutoffs = BTreeMap<String, f64>;

fn yes_from(least: f64) -> Cutoffs {
    BTreeMap::from([
        ("true".to_owned(), least),
        ("false".to_owned(), 1.0 - least),
    ])
}

fn any_from(least: f64) -> Cutoffs {
    BTreeMap::from([("*".to_owned(), least)])
}

fn none_or_from(least: f64) -> Cutoffs {
    BTreeMap::from([("*".to_owned(), least), ("none".to_owned(), 0.0)])
}

fn callers() -> Vec<(&'static str, &'static str, Cutoffs)> {
    vec![
        ("repeats_group", "pair_*", yes_from(MIN_SAME)),
        ("search_grade", "result_*", yes_from(MIN_RELEVANT)),
        ("search_grade", "used_result", any_from(0.0)),
        ("semantic_tag", "correction_*", none_or_from(MIN_PATTERN)),
        ("skill_trigger", "message_*", none_or_from(MIN_SKILL)),
        ("thread_pick", ABOUT, yes_from(ABOUT_AT)),
        ("thread_pick", QUESTION, none_or_from(MIN_PICK)),
    ]
}

fn are_alike(a: &Cutoffs, b: &Cutoffs) -> bool {
    a.keys().eq(b.keys())
        && a.values()
            .zip(b.values())
            .all(|(a, b)| (a - b).abs() < 1e-9)
}

#[tokio::test]
async fn every_question_of_the_retrieval_points_has_the_cut_off_of_its_caller() -> anyhow::Result<()>
{
    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let db = factory.acquire().await?;
    let persist = db.persist().await?;
    let stored: Vec<(String, String, Json<Cutoffs>)> = sqlx::query_as(
        "SELECT point, axis, cutoffs FROM decisions.learning_policies
          WHERE cutoffs IS NOT NULL
            AND point IN ('repeats_group', 'search_grade', 'semantic_tag', 'skill_trigger',
                          'thread_pick')
          ORDER BY point, axis",
    )
    .fetch_all(persist.pool())
    .await?;
    let callers = callers();
    let named: Vec<(&str, &str)> = stored
        .iter()
        .map(|(p, a, _)| (p.as_str(), a.as_str()))
        .collect();
    let expected: Vec<(&str, &str)> = callers.iter().map(|(p, a, _)| (*p, *a)).collect();
    assert_eq!(named, expected);
    for ((point, axis, stored), (_, _, own)) in stored.iter().zip(&callers) {
        assert!(
            are_alike(stored, own),
            "{point} {axis}: {stored:?}, not {own:?}"
        );
    }
    let (protected, costs): (Option<Vec<String>>, Value) = sqlx::query_as(
        "SELECT protected, error_costs FROM decisions.learning_policies
          WHERE point = 'repeats_group' AND axis = 'pair_*'",
    )
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(protected, Some(vec!["false".to_owned()]));
    assert_eq!(costs, json!({ "false": 2 }));
    db.cleanup().await
}
