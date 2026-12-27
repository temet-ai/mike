use std::collections::BTreeSet;

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

use super::benchmark::{AllKnown, add_benchmarks};
use super::beside::read_as_the_caller_does;
use super::case::{Cases, cases_of};
use super::evidence_store::{self, Today, evidence, reserved_groups};
use super::example_store::withdraw_what_no_longer_stands;
use super::in_use::fault_in_use;
use super::model::Model;
use super::only_compared;
use super::policy::Policy;
use super::reading::Reader;
use super::replay::{Composer, ask_todays_model, composer, todays};
use super::run_store::{self, Asked, Cause, Change, Finished, InForce, LastRun};
use super::study::{Decision, Plan, Setting, Study, plan, study};
use crate::llm::decisions::point::point_mode;
use crate::llm::decisions::record::DecisionMode;
use crate::settings::SettingsOverlay;
use crate::store::persistence::{PersistError, PersistHandle};

const NEW_GROUPS_AT_LEAST: i64 = 5;
const NEW_GROUPS_ONE_IN: i64 = 20;
const RUN_AGAIN_AFTER: Duration = Duration::hours(24);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Unchanged,
    Waiting,
    Comparing,
    Insufficient,
    Kept,
    Activated,
    TakenBack,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Learnt {
    pub asked: Asked,
    pub step: Step,
    pub reason: String,
}

pub struct Terms<'a> {
    pub overlay: &'a SettingsOverlay,
    pub decisions_are_on: bool,
    pub missing_evidence: Option<&'a str>,
    pub now: DateTime<Utc>,
}

fn good_examples(cases: &Cases) -> BTreeSet<i64> {
    cases
        .usable
        .iter()
        .filter(|case| !case.reserved)
        .map(|case| case.id)
        .collect()
}

fn learned_only_from(learned_from: &[i64], good: &BTreeSet<i64>) -> bool {
    learned_from.iter().all(|id| good.contains(id))
}

fn is_due(last: Option<&LastRun>, plan: &Plan, now: DateTime<Utc>) -> bool {
    let Some(last) = last else {
        return true;
    };
    let groups = i64::try_from(plan.groups).unwrap_or(i64::MAX);
    let enough_new = (last.groups / NEW_GROUPS_ONE_IN).max(NEW_GROUPS_AT_LEAST);
    groups - last.groups >= enough_new || now - last.finished_at >= RUN_AGAIN_AFTER
}

async fn sound_fallback(
    persist: &PersistHandle,
    in_force: &InForce,
    good: &BTreeSet<i64>,
) -> Result<Option<i64>, PersistError> {
    let Some(id) = in_force.fallback_id else {
        return Ok(None);
    };
    let Some(earlier) = run_store::earlier(persist, id).await? else {
        return Ok(None);
    };
    let is_readable = serde_json::from_value::<Model>(earlier.model)
        .is_ok_and(|model| model.fault().is_none() && model.digest() == earlier.digest);
    let is_sound = is_readable
        && !earlier.was_taken_out
        && !earlier.proof_changed
        && earlier
            .learned_from
            .is_some_and(|learned_from| learned_only_from(&learned_from, good));
    Ok(is_sound.then_some(id))
}

async fn take_back(
    persist: &PersistHandle,
    asked: &Asked,
    from: &InForce,
    to: Option<i64>,
    (cause, reason): (Cause, &str),
) -> Result<bool, PersistError> {
    let change = Change {
        expected: Some(from.artifact_id),
        to,
        cause,
        reason,
        run_id: None,
    };
    run_store::change_in_force(persist, asked, &change).await
}

async fn known_for_benchmarks(
    persist: &PersistHandle,
    asked: &Asked,
    is_enough: bool,
) -> Result<AllKnown, String> {
    if !is_enough {
        return Ok(AllKnown::default());
    }
    evidence_store::known_for_benchmarks(persist, asked)
        .await
        .map_err(|error| {
            tracing::warn!(point = %asked.point, error = %error, "learning_benchmark_keys_failed");
            "the keys for it could not be read from the database".to_owned()
        })
}

async fn studied(
    cases: Cases,
    policy: Policy,
    (reader, model): (Reader, Option<Model>),
    looks: usize,
    known: Result<AllKnown, String>,
) -> Result<Option<Study>, PersistError> {
    tokio::task::spawn_blocking(move || {
        let setting = Setting {
            policy: &policy,
            reader,
            in_force: model.as_ref(),
            looks,
        };
        let mut study = study(&cases, &setting)?;
        add_benchmarks(&cases, &setting, &known, &mut study);
        Some(study)
    })
    .await
    .map_err(|error| PersistError::DataInvariant(format!("a fit did not finish: {error}")))
}

fn step_of(study: &Study) -> Step {
    match study.decision {
        Decision::Better | Decision::Faster => Step::Activated,
        Decision::Kept => Step::Kept,
        Decision::Insufficient => Step::Insufficient,
    }
}

struct Prepared {
    cases: Cases,
    replay: Option<Composer>,
    today: Today,
    reader: Option<Reader>,
    policy: Policy,
    in_force: Option<InForce>,
}

async fn prepared(
    persist: &PersistHandle,
    asked: &Asked,
    overlay: &SettingsOverlay,
) -> Result<Prepared, PersistError> {
    withdraw_what_no_longer_stands(persist, asked).await?;
    let composer = composer(&asked.point, &asked.axis);
    let today = todays(asked, overlay);
    let replay = composer.filter(|_| !today.as_replayed.is_empty());
    let policy = run_store::policy(persist, asked).await?;
    let rows = evidence(persist, asked, &today, policy.whole_call).await?;
    let reserved = reserved_groups(persist).await?;
    let reader = if policy.whole_call {
        composer.map(|composer| Reader::WholeCall(composer.effective))
    } else {
        let read = replay.map(|composer| Reader::InItsCall(composer.effective));
        Some(read.unwrap_or(Reader::OneAnswer))
    };
    let mut cases = cases_of(&rows, &reserved);
    only_compared::keep_eligible(persist, asked, &mut cases).await?;
    Ok(Prepared {
        cases,
        replay,
        today,
        reader,
        policy,
        in_force: run_store::in_force(persist, asked).await?,
    })
}

async fn why_not_live(
    persist: &PersistHandle,
    asked: &Asked,
    terms: &Terms<'_>,
) -> Result<Option<&'static str>, PersistError> {
    let mode = point_mode(terms.decisions_are_on, terms.overlay, &asked.point);
    if mode != Some(DecisionMode::On) {
        return Ok(Some("the point is switched off"));
    }
    let is_used = run_store::is_used_live(persist, asked).await?;
    Ok((!is_used).then_some("nobody used an answer to this question in the last 14 days"))
}

async fn why_held_back(
    persist: &PersistHandle,
    asked: &Asked,
    ready: &Prepared,
    terms: &Terms<'_>,
) -> Result<Option<&'static str>, PersistError> {
    if asked.trains_separately() {
        Ok(Some(only_compared::WHY))
    } else if ready.reader.is_none() {
        Ok(Some("nobody has said how its caller reads a whole call"))
    } else if ready.policy.cutoffs.is_none() && !ready.policy.whole_call {
        Ok(Some("nobody has said which chance its caller asks for"))
    } else {
        why_not_live(persist, asked, terms).await
    }
}

enum Next {
    Study,
    Stop(Step, String),
}

async fn next_step(
    persist: &PersistHandle,
    asked: &Asked,
    (plan, good): (&Plan, &BTreeSet<i64>),
    is_live: bool,
    terms: &Terms<'_>,
) -> Result<Next, PersistError> {
    let last = run_store::last_run(persist, asked).await?;
    let same = last
        .as_ref()
        .filter(|last| last.manifest_digest == plan.manifest_digest);
    Ok(if let Some(last) = same {
        if is_live && super::speed::revisit(persist, asked, terms.overlay, last).await? {
            Next::Study
        } else {
            Next::Stop(Step::Unchanged, String::new())
        }
    } else if is_due(last.as_ref(), plan, terms.now)
        || only_compared::has_lost_a_case(persist, asked, good).await?
    {
        Next::Study
    } else {
        let reason = "too little is new since the last fit".to_owned();
        Next::Stop(Step::Waiting, reason)
    })
}

async fn with_todays_answers(
    persist: &PersistHandle,
    asked: &Asked,
    overlay: &SettingsOverlay,
    prepared: Prepared,
    plan: Plan,
) -> Result<Result<(Prepared, Plan), String>, PersistError> {
    let composer = prepared
        .replay
        .filter(|_| plan.is_enough && !plan.wanted_from_today.is_empty());
    let Some(composer) = composer else {
        return Ok(Ok((prepared, plan)));
    };
    let replayed = ask_todays_model(
        persist,
        overlay,
        composer,
        &plan.wanted_from_today,
        prepared.policy.whole_call,
    )
    .await?;
    if replayed.left > 0 {
        return Ok(Err(format!(
            "today's model still has to answer {} test cases{}",
            replayed.left,
            match (replayed.is_elsewhere, replayed.is_unreachable) {
                (true, _) => ", which only the machine it runs on may ask it",
                (_, true) => " and cannot be reached",
                _ => "",
            }
        )));
    }
    if replayed.asked == 0 {
        return Ok(Ok((prepared, plan)));
    }
    let again = self::prepared(persist, asked, overlay).await?;
    let replanned = self::plan(&again.cases, &again.policy).unwrap_or(plan);
    Ok(Ok((again, replanned)))
}

pub async fn learn_from_new_evidence(
    persist: &PersistHandle,
    asked: &Asked,
    terms: &Terms<'_>,
) -> Result<(Step, String), PersistError> {
    let mut ready = prepared(persist, asked, terms.overlay).await?;
    let good = good_examples(&ready.cases);
    if let Some(in_force) = &ready.in_force
        && let Some((cause, reason)) = fault_in_use(
            persist,
            (asked, in_force),
            (ready.reader, &ready.policy),
            &ready.cases,
        )
        .await?
    {
        let to = sound_fallback(persist, in_force, &good).await?;
        take_back(persist, asked, in_force, to, (cause, &reason)).await?;
        return Ok((Step::TakenBack, reason));
    }
    let tainted = ready.in_force.clone().filter(|in_force| {
        in_force.proof_changed || !learned_only_from(&in_force.learned_from, &good)
    });
    if let Some(missing) = terms.missing_evidence {
        let reason = format!("its evidence is not whole: {missing}");
        return without_a_new_fit(persist, asked, tainted.as_ref(), Step::Waiting, &reason).await;
    }
    let Some(mut plan) = plan(&ready.cases, &ready.policy) else {
        let reason = "no usable example";
        return without_a_new_fit(persist, asked, tainted.as_ref(), Step::Insufficient, reason)
            .await;
    };
    let held_back = why_held_back(persist, asked, &ready, terms).await?;
    if tainted.is_none() {
        let next = next_step(persist, asked, (&plan, &good), held_back.is_none(), terms).await?;
        if let Next::Stop(step, reason) = next {
            return Ok((step, reason));
        }
        if held_back.is_none() {
            match with_todays_answers(persist, asked, terms.overlay, ready, plan).await? {
                Ok(found) => (ready, plan) = found,
                Err(reason) => return Ok((Step::Comparing, reason)),
            }
        }
    }
    let fitting = Fitting {
        revision: super::speed::revision(asked, terms.overlay),
        plan,
        tainted,
        held_back,
        now: terms.now,
    };
    fit_and_record(persist, asked, ready, fitting).await
}

struct Fitting {
    revision: Option<String>,
    plan: Plan,
    tainted: Option<InForce>,
    held_back: Option<&'static str>,
    now: DateTime<Utc>,
}

async fn fit_and_record(
    persist: &PersistHandle,
    asked: &Asked,
    ready: Prepared,
    fitting: Fitting,
) -> Result<(Step, String), PersistError> {
    let Prepared {
        mut cases,
        reader,
        today,
        policy,
        in_force,
        ..
    } = ready;
    let reader = reader.unwrap_or(Reader::OneAnswer);
    let composition = match reader {
        Reader::InItsCall(effective) if fitting.plan.is_enough => {
            let of = (asked, &today);
            Some(read_as_the_caller_does(persist, of, &mut cases, &policy, effective).await?)
        }
        _ => None,
    };
    let compared = in_force.as_ref().filter(|_| fitting.tainted.is_none());
    let model = compared.and_then(|in_force| in_force.model.clone());
    let Plan {
        test_ids,
        manifest_digest,
        ..
    } = &fitting.plan;
    let looks = run_store::earlier_looks(persist, asked, test_ids, manifest_digest).await?;
    let known = known_for_benchmarks(persist, asked, fitting.plan.is_enough).await;
    let Some(mut study) = studied(cases, policy.clone(), (reader, model), looks, known).await?
    else {
        let (tainted, reason) = (fitting.tainted.as_ref(), "no usable example");
        return without_a_new_fit(persist, asked, tainted, Step::Insufficient, reason).await;
    };
    if let Some(composition) = composition {
        study.metrics["composition"] = composition;
    }
    if let Some(reason) = fitting.held_back {
        study = held_back(study, reason);
    } else if run_store::is_taken_out_by_hand(persist, asked).await? {
        study = left_to_the_operator(study);
    } else {
        let revision = fitting.revision.as_deref();
        super::speed::verify(persist, asked, revision, &policy, &mut study).await?;
    }
    let finished = Finished {
        study: &study,
        policy: &policy,
        compared_with: compared.map(|in_force| in_force.artifact_id),
        in_force: in_force.as_ref().map(|in_force| in_force.artifact_id),
        started_at: fitting.now,
    };
    let (_, activated) = run_store::record(persist, asked, &finished).await?;
    if fitting.tainted.is_some() && !activated {
        let (tainted, step) = (fitting.tainted.as_ref(), step_of(&study));
        return without_a_new_fit(persist, asked, tainted, step, &study.reason).await;
    }
    Ok((step_of(&study), study.reason))
}

fn passed(study: &Study) -> bool {
    matches!(study.decision, Decision::Better | Decision::Faster)
}

fn held_back(mut study: Study, why: &str) -> Study {
    study.metrics["held_back"] = why.into();
    if passed(&study) {
        study.decision = Decision::Kept;
        study.reason = format!("it passed, but {why}: {}", study.reason);
    }
    study
}

fn left_to_the_operator(mut study: Study) -> Study {
    if passed(&study) {
        study.decision = Decision::Kept;
        study.reason = format!(
            "it passed, but the last model was taken out by hand, so one has to be put in by hand: {}",
            study.reason
        );
    }
    study
}

pub async fn put_in_force_by_hand(
    persist: &PersistHandle,
    asked: &Asked,
    artifact_id: Option<i64>,
    reason: &str,
) -> Result<bool, PersistError> {
    only_compared::may_be_put_in_force(asked, artifact_id)?;
    let in_force = run_store::in_force(persist, asked).await?;
    let change = Change {
        expected: in_force.map(|in_force| in_force.artifact_id),
        to: artifact_id,
        cause: Cause::ByHand,
        reason,
        run_id: None,
    };
    run_store::change_in_force(persist, asked, &change).await
}

async fn without_a_new_fit(
    persist: &PersistHandle,
    asked: &Asked,
    tainted: Option<&InForce>,
    step: Step,
    why: &str,
) -> Result<(Step, String), PersistError> {
    let Some(tainted) = tainted else {
        return Ok((step, why.to_owned()));
    };
    let reason = format!(
        "examples it learned from or was tested on were corrected or withdrawn, and no new fit replaces it: {why}"
    );
    let because = (Cause::EvidenceWithdrawn, reason.as_str());
    take_back(persist, asked, tainted, None, because).await?;
    Ok((Step::TakenBack, reason))
}
