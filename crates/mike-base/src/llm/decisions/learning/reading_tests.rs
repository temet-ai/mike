use std::collections::{BTreeMap, BTreeSet};

use chrono::Duration;
use serde_json::{Map, Value, json};

use super::beside::Beside;
use super::case::{Case, Evidence, cases_of};
use super::census::{Census, Sample};
use super::cutoffs::Cutoffs;
use super::evidence_store::{Today, evidence as evidence_of};
use super::made_up_cases::{Dice, alone_with_the_models_in_force_now, day, evidence};
use super::model::{Input, Kind, Model};
use super::policy::Policy;
use super::population::Opportunity;
use super::reading::{Reader, THIS_QUESTION};
use super::run_store::questions as questions_with_examples;
use super::served::{CALL_NOT_WHOLE, NOT_SURE_ENOUGH, Served, put_in_force};
use super::split::split;
use super::study::{Decision, Setting, study};
use super::{NewExample, answer, answers_all, upsert_examples};
use crate::llm::decisions::{Answer, Question};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::TestDb;

fn the_best_above_half(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let mine = ask[THIS_QUESTION].as_str()?;
    let best = answers
        .iter()
        .filter_map(|(key, answer)| Some((key, answer.noul()?)))
        .filter(|(_, chance)| *chance >= 0.5)
        .max_by(|one, other| one.1.total_cmp(&other.1));
    Some(best.is_some_and(|(key, _)| key == mine).to_string())
}

const PICK: Reader = Reader::WholeCall(the_best_above_half);

fn rising_with_fit(decides_from: f64) -> Model {
    Model {
        kind: Kind::YesNo,
        inputs: vec![Input {
            name: "fit".to_owned(),
            always: true,
            low: 0.0,
            high: 1.0,
            spread: 0.1,
        }],
        answers: vec!["false".to_owned(), "true".to_owned()],
        weights: vec![vec![1.0]],
        base: vec![-5.0],
        temperature: 1.0,
        decides_from,
        cutoffs: Cutoffs::none_needed(),
    }
}

fn call_of(fits: &[Option<f64>]) -> (Value, BTreeMap<String, Question>) {
    let mut numbers = Map::new();
    let mut questions = BTreeMap::new();
    for (index, fit) in fits.iter().enumerate() {
        let key = format!("candidate_{index}");
        if let Some(fit) = fit {
            numbers.insert(key.clone(), json!({ "fit": fit }));
        }
        questions.insert(
            key,
            crate::llm::decisions::point::noul("Same?", "Yes.", "No."),
        );
    }
    (json!({ "_learning": numbers }), questions)
}

fn ask_about(index: usize, fits: &[Option<f64>]) -> Value {
    let (state, questions) = call_of(fits);
    json!({"state": state, "questions": questions, THIS_QUESTION: format!("candidate_{index}")})
}

fn case_with(ask: Value) -> anyhow::Result<Case> {
    let mut row = evidence(1, day(1), json!({"fit": 0.5}), "true");
    row.ask = Some(ask);
    let mut cases = cases_of(&[row], &BTreeSet::new());
    cases.usable.pop().ok_or_else(|| anyhow::anyhow!("no case"))
}

#[test]
fn blocked_replacement_keeps_only_a_verified_call_and_gains_nothing() -> anyhow::Result<()> {
    let reader = Reader::InItsCall(|answers, _| {
        (answers.get("candidate_0")?.noul()? < 0.5).then(|| "false".to_owned())
    });
    let ask = ask_about(0, &[Some(0.5)]);
    let mut case = case_with(ask.clone())?;
    case.incumbent = Some("false".into());
    let original = json!({"candidate_0": {"type": "noul", "noul": 0.1}});
    case.beside = Beside::read(original, ask, "candidate_*");
    let mut model = rising_with_fit(0.0);
    model.base[0] = -4.0;
    assert_eq!(
        Reader::OneAnswer.decided(&model, &case),
        Some("true".into())
    );
    assert_eq!(reader.applied(&model, &case), None);
    model.decides_from = 0.9;
    assert_eq!(reader.applied(&model, &case), case.incumbent);
    model.decides_from = 0.0;
    model.cutoffs = Cutoffs::of(&[("false", 0.0)]);
    assert_eq!(reader.read(&model, &case), None);

    let live = Census {
        items: vec![Opportunity {
            item_id: case.id,
            item_key: case.item_key.clone(),
            group_keys: vec![case.group_name.clone()],
            first_asked_at: case.decided_at,
            example_id: Some(case.id),
            answer: case.incumbent.clone(),
            effective: case.incumbent.clone(),
            status: Some("delivered".into()),
            yes_no: true,
        }],
        groups: vec![case.group],
        ..Census::default()
    };
    let setting = Setting {
        reader,
        policy: &Policy::default(),
        in_force: None,
        looks: 0,
    };
    let mut parts = split(std::slice::from_ref(&case), setting.policy)
        .ok_or_else(|| anyhow::anyhow!("no split"))?;
    parts.census = Some(&live);
    let sample = Sample::of(&parts, &setting, &model, 1);
    assert_eq!(sample.report["no_context"], 0);
    assert_eq!(sample.report["paired"], 1);
    assert_eq!(sample.report["worst_case"]["gain"], 0.0);
    assert_eq!(sample.observed[0].before, case.incumbent);
    assert_eq!(sample.observed[0].after, case.incumbent);

    case.incumbent = None;
    assert_eq!(reader.applied(&model, &case), None);
    case.incumbent = Some("true".into());
    assert_eq!(reader.applied(&model, &case), None);
    case.incumbent = Some("false".into());
    case.beside = None;
    assert_eq!(reader.applied(&model, &case), None);
    Ok(())
}

#[test]
fn read_whole_call_gives_what_the_caller_would_do_with_all_answers() -> anyhow::Result<()> {
    let fits = [Some(0.9), Some(0.7), Some(0.1)];
    let model = rising_with_fit(0.0);
    let mut picked = Vec::new();
    for index in 0..fits.len() {
        let case = case_with(ask_about(index, &fits))?;
        picked.push(PICK.decided(&model, &case));
        assert_ne!(Reader::OneAnswer.decided(&model, &case), None);
    }
    let expected = ["true", "false", "false"].map(|answer| Some(answer.to_owned()));
    assert_eq!(
        picked, expected,
        "the second is likely too, but the caller takes one"
    );
    Ok(())
}

#[test]
fn read_whole_call_is_as_sure_as_its_least_sure_answer() -> anyhow::Result<()> {
    let case = case_with(ask_about(0, &[Some(1.0), Some(0.52)]))?;
    let sure = rising_with_fit(0.0);
    let read = PICK
        .read(&sure, &case)
        .ok_or_else(|| anyhow::anyhow!("not read"))?;
    assert!((0.5..0.6).contains(&read.confidence), "{read:?}");
    assert_eq!(PICK.decided(&rising_with_fit(0.9), &case), None);
    Ok(())
}

#[test]
fn read_whole_call_with_any_miss_is_left_to_todays_answer() -> anyhow::Result<()> {
    let model = rising_with_fit(0.0);
    let without_numbers = case_with(ask_about(0, &[Some(0.9), None]))?;
    assert_eq!(PICK.decided(&model, &without_numbers), None);

    let mut unnamed = ask_about(0, &[Some(0.9), Some(0.2)]);
    unnamed[THIS_QUESTION] = Value::Null;
    assert_eq!(PICK.decided(&model, &case_with(unnamed)?), None);

    let mut other_question = ask_about(0, &[Some(0.9)]);
    other_question["questions"]["parked"] = other_question["questions"]["candidate_0"].clone();
    other_question["state"]["_learning"]["parked"] = json!({"fit": 0.1});
    assert_eq!(PICK.decided(&model, &case_with(other_question)?), None);

    let mut never_stored = case_with(json!({}))?;
    never_stored.ask = None;
    assert_eq!(PICK.decided(&model, &never_stored), None);
    Ok(())
}

fn serve(decides_from: f64) {
    let model = rising_with_fit(decides_from);
    put_in_force(vec![Served {
        point: "a_point".to_owned(),
        variant: "v1".to_owned(),
        axis: "candidate_*".to_owned(),
        artifact_id: 1,
        digest: model.digest(),
        model,
        cutoffs_now: None,
        whole_call: true,
    }]);
}

#[test]
fn answer_whole_call_decides_all_or_nothing() {
    let _alone = alone_with_the_models_in_force_now();
    serve(0.9);
    let decided = |fits: &[Option<f64>]| {
        let (state, questions) = call_of(fits);
        let answers = answer("a_point", "v1", &state, &questions);
        let reasons: Vec<_> = answers.values().map(|one| one.set_aside_by).collect();
        let all = answers_all("a_point", "v1", [(&state, &questions)].into_iter());
        assert_eq!(
            all,
            answers.len() == fits.len() && answers.values().all(|one| one.decides)
        );
        reasons
    };

    assert_eq!(decided(&[Some(1.0), Some(0.0)]), [None, None]);
    assert_eq!(
        decided(&[Some(1.0), Some(0.5), Some(0.0)]),
        [
            Some(CALL_NOT_WHOLE),
            Some(NOT_SURE_ENOUGH),
            Some(CALL_NOT_WHOLE)
        ]
    );
    assert_eq!(decided(&[Some(1.0), None]), [Some(CALL_NOT_WHOLE)]);
}

#[test]
fn answer_whole_call_with_a_question_no_model_answers_is_set_aside() {
    let _alone = alone_with_the_models_in_force_now();
    serve(0.5);
    let (state, mut questions) = call_of(&[Some(1.0)]);
    questions.insert(
        "parked".to_owned(),
        crate::llm::decisions::point::noul("Parked?", "Yes.", "No."),
    );
    let answers = answer("a_point", "v1", &state, &questions);
    assert!(
        answers
            .values()
            .all(|one| one.set_aside_by == Some(CALL_NOT_WHOLE))
    );
    assert!(!answers.is_empty());
}

fn calls(count: i64, one_has_no_numbers: bool) -> Vec<Evidence> {
    let mut dice = Dice(5);
    let mut rows = Vec::new();
    for call in 0..count {
        let mut fits: Vec<Option<f64>> = (0..3).map(|_| Some(dice.share())).collect();
        let shares: Vec<f64> = fits
            .iter()
            .flatten()
            .map(|fit| fit + 0.1 * dice.share())
            .collect();
        let best = shares
            .iter()
            .enumerate()
            .max_by(|one, other| one.1.total_cmp(other.1))
            .filter(|(_, share)| **share > 0.55)
            .map(|(index, _)| index);
        if one_has_no_numbers {
            fits.push(None);
        }
        for index in 0..3 {
            let id = call * 3 + i64::try_from(index).unwrap_or(0);
            let numbers = json!({"fit": fits[index]});
            let at = day(0) + Duration::hours(call * 60 * 24 / count);
            let mut row = evidence(id, at, numbers, &(best == Some(index)).to_string());
            row.group_key = format!("call:{call}");
            row.incumbent = Some((index == 0).to_string());
            row.ask = Some(ask_about(index, &fits));
            rows.push(row);
        }
    }
    rows
}

#[test]
fn study_whole_calls_measures_the_pick_and_not_each_answer() -> anyhow::Result<()> {
    let policy = Policy {
        whole_call: true,
        ..Policy::default()
    };
    let studied = |rows: &[Evidence]| {
        let setting = Setting {
            policy: &policy,
            reader: PICK,
            in_force: None,
            looks: 0,
        };
        study(&cases_of(rows, &BTreeSet::new()), &setting)
            .ok_or_else(|| anyhow::anyhow!("nothing to study"))
    };

    let better = studied(&calls(300, false))?;
    assert_eq!(better.decision, Decision::Better, "{}", better.reason);

    let never_whole = studied(&calls(300, true))?;
    assert_eq!(never_whole.decision, Decision::Kept);
    assert_eq!(never_whole.metrics["model"]["answered"], 0);
    assert_eq!(never_whole.metrics["compared"]["wins"], 0);
    assert_eq!(never_whole.metrics["compared"]["losses"], 0);
    Ok(())
}

const A_KEPT_CALL: &str = "WITH record AS (
    INSERT INTO decisions.records
           (point, mode, question_set, question_set_hash, model_requested, state, questions,
            request_body, outcome)
    VALUES ('a_point', 'on', 'v1', 'h', 'local/small-1', '{\"text\": \"as asked\"}', $1, '{}', 'ok')
    RETURNING id
), due AS (
    INSERT INTO decisions.opportunities
           (id, point, variant, subject_key, group_key, eligibility, first_asked_at, known_until)
    VALUES (gen_random_uuid(), 'a_point', 'v1', 'topic:1', 'topic:1', 'eligible', now(), now())
    RETURNING id
), items AS (
    INSERT INTO decisions.items (opportunity_id, question_key, axis, item_key, position, target_type)
    SELECT due.id, 'candidate_' || n, 'candidate_*', 'pair:' || n, n, 'yes_no'
      FROM due, generate_series(0, 1) AS n
), kept AS (
    INSERT INTO decisions.snapshots (opportunity_id, state_hash, features)
    SELECT id, 'h', $2 FROM due
)
INSERT INTO decisions.attempts
       (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, record_id, asked_at)
SELECT gen_random_uuid(), due.id, 'active', 'fresh', 'answered', 'local/small-1', 'r', record.id, now()
  FROM due, record";

async fn rebuilt(
    persist: &PersistHandle,
    variant: &str,
    whole: bool,
) -> anyhow::Result<Option<Value>> {
    Ok(sqlx::query_scalar(
        "SELECT decisions.learning_call('a_point', $1, 'candidate_*', 'pair:1', now(), $2)",
    )
    .bind(variant)
    .bind(whole)
    .fetch_one(persist.pool())
    .await?)
}

#[tokio::test]
async fn evidence_without_its_call_gets_the_call_that_was_kept_when_it_was_asked()
-> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let persist = db.persist().await?;
    let (mut state, mut questions) = call_of(&[Some(0.9), Some(0.2)]);
    sqlx::query(A_KEPT_CALL)
        .bind(serde_json::to_value(&questions)?)
        .bind(&state["_learning"])
        .execute(persist.pool())
        .await?;
    sqlx::query(
        "INSERT INTO decisions.learning_sources
                (point, source, version, writer, role, observes, reason, whole_point)
         VALUES ('a_point', 'review', 1, 'operator', 'fit', 'a test event', 'a test', true)",
    )
    .execute(persist.pool())
    .await?;
    let now = chrono::Utc::now();
    let example = NewExample {
        point: "a_point".to_owned(),
        variant: "v1".to_owned(),
        axis: "candidate_*".to_owned(),
        item_key: "pair:1".to_owned(),
        group_key: "topic:1".to_owned(),
        session_id: None,
        decided_at: now,
        available_at: now,
        features: json!({"fit": 0.2}),
        target: "false".to_owned(),
        incumbent: Some("false".to_owned()),
        ask: None,
        writer: "operator".to_owned(),
        source: "review".to_owned(),
        source_version: 1,
        source_key: "review:1".to_owned(),
    };
    upsert_examples(&persist, &[example]).await?;
    let asked = questions_with_examples(&persist).await?.remove(0);

    let plain = evidence_of(&persist, &asked, &Today::default(), false).await?;
    assert_eq!(plain[0].ask, None);
    let whole = evidence_of(&persist, &asked, &Today::default(), true).await?;
    let ask = whole[0].ask.clone().unwrap_or_default();
    assert_eq!(ask[THIS_QUESTION], "candidate_1");
    assert_eq!(ask["state"]["text"], "as asked");
    let one = rebuilt(&persist, "v1", false).await?;
    let one = one.unwrap_or_default();
    for part in [&one["questions"], &one["state"]["_learning"]] {
        let keys: Vec<&String> = part.as_object().into_iter().flat_map(Map::keys).collect();
        assert_eq!(
            keys,
            ["candidate_1"],
            "a caller that reads one answer gets one"
        );
    }
    state["_learning"]["situation"] = json!({"fit": 0.4});
    questions.insert("situation".to_owned(), questions["candidate_0"].clone());
    sqlx::query("UPDATE decisions.records SET questions = $1")
        .bind(serde_json::to_value(&questions)?)
        .execute(persist.pool())
        .await?;
    sqlx::query("UPDATE decisions.snapshots SET features = $1")
        .bind(&state["_learning"])
        .execute(persist.pool())
        .await?;
    let beside = rebuilt(&persist, "v1", false).await?.unwrap_or_default();
    for part in [&beside["questions"], &beside["state"]["_learning"]] {
        let keys: Vec<&String> = part.as_object().into_iter().flat_map(Map::keys).collect();
        assert_eq!(
            keys,
            ["candidate_1", "situation"],
            "some callers read another kind beside it"
        );
    }
    sqlx::query("UPDATE decisions.snapshots SET features = '{}'")
        .execute(persist.pool())
        .await?;
    let without_numbers = rebuilt(&persist, "v1", true).await?.unwrap_or_default();
    assert_eq!(
        without_numbers["state"],
        json!({"text": "as asked"}),
        "the facts can be read"
    );
    let none = rebuilt(&persist, "v2", true).await?;
    assert_eq!(none, None);
    let cases = cases_of(&whole, &BTreeSet::new());
    let read = PICK.decided(&rising_with_fit(0.0), &cases.usable[0]);
    assert_eq!(read.as_deref(), Some("false"));
    persist.pool().close().await;
    db.cleanup().await
}
