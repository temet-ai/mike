use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::beside::read_as_the_caller_does;
use super::case::{Case, cases_of};
use super::cycle_db_tests::{World, asked};
use super::evidence_store::{Today, evidence};
use super::replay::todays;
use super::run_store::policy;
use crate::llm::decisions::Answer;
use crate::settings::SettingsOverlay;

const THEIR_RECORDS: &str = "WITH given AS (
    SELECT a.id AS attempt, o.id AS opportunity, i.item_key, e.incumbent,
           row_number() OVER (ORDER BY i.item_key) AS nth
      FROM decisions.attempts a
      JOIN decisions.opportunities o ON o.id = a.opportunity_id
      JOIN decisions.items i ON i.opportunity_id = o.id
      JOIN decisions.learning_examples e ON e.item_key = i.item_key AND e.axis = i.axis
     WHERE e.incumbent IS NOT NULL
), asked AS (
    SELECT jsonb_object_agg(key, '{\"type\": \"noul\", \"instructions\": \"?\",
                                   \"criteria\": {\"true\": \"\", \"false\": \"\"}}'::jsonb) AS questions
      FROM unnest(ARRAY[$1, 'fault']) AS key
), records AS (
    INSERT INTO decisions.records
           (point, mode, question_set, question_set_hash, model_requested, state, questions,
            request_body, outcome, answers, composed, source_ref)
    SELECT $2, 'on', $3, 'h', 'local/test', '{\"said\": \"words\"}', asked.questions, '{}', 'ok',
           jsonb_build_object(
               $1, jsonb_build_object('type', 'noul', 'noul', CASE g.incumbent WHEN 'true' THEN 0.9 ELSE 0.1 END),
               'fault', jsonb_build_object('type', 'noul', 'noul', 0.1)),
           '{\"score\": 0.7}', g.attempt::text
      FROM given g, asked
    RETURNING id, source_ref
), snapshots AS (
    INSERT INTO decisions.snapshots (opportunity_id, state_hash)
    SELECT opportunity, 'h' FROM given
)
UPDATE decisions.attempts a SET record_id = r.id FROM records r WHERE r.source_ref = a.id::text";

fn no_fault_and_a_score(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let said = |key: &str| answers.get(key).and_then(Answer::noul);
    let is_whole = ask["composed"]["score"] == 0.7 && ask["state"]["said"] == "words";
    let agrees = said("right")?;
    is_whole.then(|| said("fault").map(|fault| (fault < 0.4 && agrees >= 0.5).to_string()))?
}

fn has_its_call(cases: &[Case]) -> usize {
    cases.iter().filter(|case| case.beside.is_some()).count()
}

#[tokio::test]
async fn calls_come_with_every_answer_and_what_the_caller_made_of_them() -> anyhow::Result<()> {
    let Some(world) = World::with_evidence().await? else {
        return Ok(());
    };
    let persist = &world.persist;
    sqlx::query(THEIR_RECORDS)
        .bind(&asked().axis)
        .bind(&asked().point)
        .bind(&asked().variant)
        .execute(persist.pool())
        .await?;
    let today = todays(&asked(), &SettingsOverlay::default());
    let policy = policy(persist, &asked()).await?;
    let read = async |today: &Today| {
        let rows = evidence(persist, &asked(), today, false).await?;
        let mut cases = cases_of(&rows, &BTreeSet::new());
        let of = (&asked(), today);
        let told =
            read_as_the_caller_does(persist, of, &mut cases, &policy, no_fault_and_a_score).await?;
        anyhow::Ok((told, has_its_call(&cases.usable)))
    };

    let (told, with_call) = read(&today).await?;
    assert_ne!(with_call, 0);
    assert_eq!(told["read_as_the_caller_does"], with_call);
    assert_eq!(told["counted_as_unchanged"], 0, "{told}");

    sqlx::query("UPDATE decisions.records SET answers = answers - 'fault'")
        .execute(persist.pool())
        .await?;
    let (told, with_call) = read(&today).await?;
    assert_eq!(with_call, 0, "half a call explains nothing");
    assert_eq!(told["counted_as_unchanged"], told["answered_before"]);
    world.close().await
}
