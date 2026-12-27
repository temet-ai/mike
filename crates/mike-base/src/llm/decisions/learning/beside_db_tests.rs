use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};

use super::beside::read_as_the_caller_does;
use super::case::{Case, cases_of};
use super::cycle_db_tests::{World, asked};
use super::evidence_store::{Today, evidence};
use super::policy::Policy;
use super::replay::{Rebuilder, Rebuilding, install_rebuilders, todays};
use super::replay_tests::a_session;
use super::run_store::policy;
use super::{NewExample, digest_of, made_from, origin_there, upsert_examples};
use crate::llm::decisions::Answer;
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;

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

const THEIR_REPLAYS: &str =
    "INSERT INTO decisions.learning_replays (example_id, model, answer, answers)
    SELECT e.id, $1, 'false', jsonb_build_object(
               $2::text, '{\"type\": \"noul\", \"noul\": 0.1}'::jsonb,
               'fault', '{\"type\": \"noul\", \"noul\": 0.1}'::jsonb)
      FROM decisions.learning_evidence e
     WHERE e.item_key = ANY($3)";

const ANOTHER_CALL_ABOUT_IT: &str = "WITH old AS (
    SELECT o.id, a.id AS attempt, a.record_id, gen_random_uuid() AS new_id
      FROM decisions.items i
      JOIN decisions.opportunities o ON o.id = i.opportunity_id
      JOIN decisions.attempts a ON a.opportunity_id = o.id AND a.record_id IS NOT NULL
     WHERE i.item_key = $1
), opportunities AS (
    INSERT INTO decisions.opportunities
           (id, point, variant, subject_key, group_key, eligibility, first_asked_at, known_until)
    SELECT old.new_id, o.point, o.variant, o.subject_key, o.group_key, o.eligibility,
           o.first_asked_at, o.known_until
      FROM old JOIN decisions.opportunities o ON o.id = old.id
), items AS (
    INSERT INTO decisions.items (opportunity_id, question_key, axis, item_key, position, target_type)
    SELECT old.new_id, i.question_key, i.axis, i.item_key, i.position, i.target_type
      FROM old JOIN decisions.items i ON i.opportunity_id = old.id
), snapshots AS (
    INSERT INTO decisions.snapshots (opportunity_id, state_hash) SELECT new_id, 'h' FROM old
), records AS (
    INSERT INTO decisions.records
           (point, mode, question_set, question_set_hash, model_requested, state, questions,
            request_body, outcome, answers, composed)
    SELECT r.point, r.mode, r.question_set, r.question_set_hash, r.model_requested,
           '{\"said\": \"words of another call\"}', r.questions, '{}', r.outcome, r.answers, r.composed
      FROM old JOIN decisions.records r ON r.id = old.record_id
    RETURNING id
)
INSERT INTO decisions.attempts
       (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at, record_id)
SELECT gen_random_uuid(), old.new_id, a.role, a.origin, a.outcome, a.answerer, a.answerer_revision,
       a.asked_at - interval '1 second', records.id
  FROM old JOIN decisions.attempts a ON a.id = old.attempt CROSS JOIN records";

const REPLAYED_BY: &str = "today's model, applied as v1";
const AS_ASKED: &str = "words of the replay";
const SAME_TEXT: &str = "case:599";
const OTHER_TEXT: &str = "case:598";
const NO_TEXT: &str = "case:597";
const ASKED_TWICE: &str = "case:596";

static TIMES_BUILT: AtomicUsize = AtomicUsize::new(0);

fn the_ask(words: &str) -> Value {
    let question =
        json!({"type": "noul", "instructions": "?", "criteria": {"true": "", "false": ""}});
    json!({"state": {"said": words}, "questions": {"right": question.clone(), "fault": question}})
}

fn built_again<'a>(_: &'a PersistHandle, source_key: &'a str) -> Rebuilding<'a> {
    TIMES_BUILT.fetch_add(1, Ordering::Relaxed);
    Box::pin(async move { Ok((source_key != NO_TEXT).then(|| the_ask(AS_ASKED))) })
}

fn with_only_a_digest(example: &NewExample, session: i64) -> Option<NewExample> {
    let words = match example.item_key.as_str() {
        SAME_TEXT | NO_TEXT => AS_ASKED,
        OTHER_TEXT => "words it no longer has",
        _ => return None,
    };
    let ask = the_ask(words);
    let digest = json!({"digest": digest_of(&ask["state"], &ask["questions"])});
    Some(NewExample {
        ask: Some(made_from(digest, [origin_there("session", session)])),
        ..example.clone()
    })
}

async fn replay_three_known_by_a_digest(world: &World) -> anyhow::Result<()> {
    install_rebuilders(vec![Rebuilder {
        source: "receipt",
        source_version: 1,
        rebuild: built_again,
    }]);
    let session = a_session(&world.persist).await?;
    let examples: Vec<NewExample> = world
        .examples
        .iter()
        .filter_map(|example| with_only_a_digest(example, session))
        .collect();
    let synced = upsert_examples(&world.persist, &examples).await?;
    assert_eq!(synced.revised, 3);
    sqlx::query(THEIR_REPLAYS)
        .bind(REPLAYED_BY)
        .bind(&asked().axis)
        .bind([SAME_TEXT, OTHER_TEXT, NO_TEXT].map(str::to_owned).to_vec())
        .execute(world.persist.pool())
        .await?;
    Ok(())
}

fn no_fault_and_a_score(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let said = |key: &str| answers.get(key).and_then(Answer::noul);
    let state = &ask["state"]["said"];
    let is_live = ask["composed"]["score"] == 0.7 && state == "words";
    let is_replay = ask.get("composed").is_none() && state == AS_ASKED;
    let is_about_it = ask["question_key"] == "right";
    let agrees = said("right")?;
    (is_about_it && (is_live || is_replay))
        .then(|| said("fault").map(|fault| (fault < 0.4 && agrees >= 0.5).to_string()))?
}

struct Read {
    told: Value,
    cases: Vec<Case>,
}

impl Read {
    async fn of(world: &World, policy: &Policy, today: &Today) -> anyhow::Result<Self> {
        let rows = evidence(&world.persist, &asked(), today, false).await?;
        let mut cases = cases_of(&rows, &BTreeSet::new());
        let of = (&asked(), today);
        let read = no_fault_and_a_score;
        let told = read_as_the_caller_does(&world.persist, of, &mut cases, policy, read).await?;
        Ok(Self {
            told,
            cases: cases.usable,
        })
    }

    fn with_their_call(&self) -> usize {
        let with_call = self.cases.iter().filter(|case| case.beside.is_some());
        with_call.count()
    }

    fn left_out(&self) -> (&Value, &Value) {
        let left_out = &self.told["left_out_of_the_comparison"];
        (
            &left_out["their_call_is_missing"],
            &left_out["their_call_gives_another_answer"],
        )
    }

    fn case(&self, item_key: &str) -> Option<&Case> {
        self.cases.iter().find(|case| case.item_key == item_key)
    }
}

#[tokio::test]
async fn calls_come_with_every_answer_and_what_the_caller_made_of_them() -> anyhow::Result<()> {
    let Some(world) = World::with_evidence().await? else {
        return Ok(());
    };
    let pool = world.persist.pool();
    sqlx::query(THEIR_RECORDS)
        .bind(&asked().axis)
        .bind(&asked().point)
        .bind(&asked().variant)
        .execute(pool)
        .await?;
    let today = todays(&asked(), &SettingsOverlay::default());
    let policy = policy(&world.persist, &asked()).await?;

    let live = Read::of(&world, &policy, &today).await?;
    assert_ne!(live.with_their_call(), 0);
    assert_eq!(live.told["read_as_the_caller_does"], live.with_their_call());
    assert_eq!(live.told["answered_before"], live.with_their_call());
    assert_eq!(live.left_out(), (&json!(0), &json!(0)), "{}", live.told);

    replay_three_known_by_a_digest(&world).await?;
    let replayed_by = Today {
        as_replayed: REPLAYED_BY.to_owned(),
        ..today.clone()
    };
    let replayed = Read::of(&world, &policy, &replayed_by).await?;
    assert_eq!(
        replayed.left_out(),
        (&json!(2), &json!(0)),
        "{}",
        replayed.told
    );
    assert_eq!(
        replayed.told["answered_before"],
        live.told["answered_before"]
    );
    assert_eq!(replayed.with_their_call(), live.with_their_call() - 2);
    assert_eq!(replayed.told["texts_built_again"], 1);
    assert_eq!(TIMES_BUILT.load(Ordering::Relaxed), 3, "one build a case");
    for (item_key, is_known) in [(SAME_TEXT, true), (OTHER_TEXT, false), (NO_TEXT, false)] {
        let case = replayed.case(item_key);
        let incumbent = case.and_then(|case| case.incumbent.as_deref());
        assert_eq!(incumbent, Some("false"), "{item_key}");
        let has_its_call = case.is_some_and(|case| case.beside.is_some());
        assert_eq!(has_its_call, is_known, "{item_key}");
    }

    let added = sqlx::query(ANOTHER_CALL_ABOUT_IT).bind(ASKED_TWICE);
    assert_eq!(added.execute(pool).await?.rows_affected(), 1);
    let mixed = Read::of(&world, &policy, &today).await?;
    assert_eq!(mixed.left_out(), (&json!(1), &json!(0)), "{}", mixed.told);
    let of_two_calls = mixed.case(ASKED_TWICE).map(|case| case.beside.is_none());
    assert_eq!(
        of_two_calls,
        Some(true),
        "answers of one, text of the other"
    );

    sqlx::query("UPDATE decisions.records SET answers = answers - 'fault'")
        .execute(pool)
        .await?;
    let half = Read::of(&world, &policy, &today).await?;
    assert_eq!(half.with_their_call(), 0, "half a call explains nothing");
    assert_eq!(half.told["read_as_the_caller_does"], 0);
    assert_ne!(half.left_out().1, &json!(0));
    world.close().await
}
