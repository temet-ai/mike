use std::collections::HashMap;
use std::time::Duration;

use chrono::{DateTime, Utc};

use super::interjection::{self, Interjection};
use super::triggers::user_prompt_trigger::typed_by_a_person;
use crate::llm::decisions::learning;
use crate::llm::decisions::point::Decider;
use crate::session_state::actors::{self, Inputs, Policy};
use crate::session_state::{LaunchedFor, Launcher};
use crate::steerer::correction_classifier as classifier;
use crate::steerer::gate::strip_harness_scaffold;
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::interjections::PastInterjection;
use crate::store::persistence::interjections::refusals::AskedOf;
use crate::store::persistence::{PersistError, PersistHandle};

const BATCH: i64 = 200;
const READ: i64 = 1000;
const PER_PASS: u64 = 50;
const LOOKS_BACK: Duration = Duration::from_secs(3 * 24 * 3600);

pub const POLICY: Policy = classifier::POLICY.within(LOOKS_BACK);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Tally {
    pub found: u64,
    pub recorded: u64,
    pub classified: u64,
    pub held: u64,
    pub nobody_answers: bool,
}

pub async fn run(
    persist: &PersistHandle,
    from: DateTime<Utc>,
    decider: Option<&Decider>,
) -> Result<Tally, PersistError> {
    let mut tally = Tally::default();
    let mut after = 0;
    loop {
        let batch = persist
            .dossier()
            .past_interjections(from, after, BATCH)
            .await?;
        let Some(last) = batch.last() else {
            return Ok(tally);
        };
        after = last.request_id;
        for past in batch.iter().filter_map(typed) {
            tally.found += 1;
            let Some(decider) = decider else {
                continue;
            };
            let reading = interjection::record(persist, &past, Some(decider)).await?;
            tally.recorded += 1;
            tally.classified += u64::from(reading.interjection.is_some());
        }
    }
}

pub async fn fill_missing_kinds(
    decider: Decider,
    now: DateTime<Utc>,
) -> Result<Tally, PersistError> {
    let decider = decider.with_policy(&POLICY);
    let persist = decider.persist();
    let since = now - LOOKS_BACK;
    let waiting = persist
        .dossier()
        .interjections_without_a_kind(since, READ)
        .await?;
    let askable = askable(persist, &waiting).await;
    let refused = refused_before(&decider, since, &askable).await?;
    let mut tally = Tally::default();
    for past in &askable {
        if tally.found == PER_PASS {
            break;
        }
        if would_be_refused_again(persist, past, &refused).await {
            tally.held += 1;
            continue;
        }
        actors::views_for(persist, &[past.session_db_id]).await;
        let reading = interjection::record(persist, past, Some(&decider)).await?;
        tally.found += 1;
        tally.classified += u64::from(reading.interjection.is_some());
        tally.nobody_answers = reading.nobody_answers;
        if tally.nobody_answers {
            break;
        }
    }
    Ok(tally)
}

async fn refused_before(
    decider: &Decider,
    since: DateTime<Utc>,
    askable: &[Interjection],
) -> Result<HashMap<i64, String>, PersistError> {
    let requests: Vec<i64> = askable.iter().map(|past| past.request_id).collect();
    let asked = AskedOf {
        point: classifier::POINT,
        question_set: classifier::INTERJECTION_SET,
        answerer: &decider.answerer_revision(classifier::INTERJECTION_SET),
        reads_embeddings: learning::version(classifier::POINT, classifier::INTERJECTION_SET)
            .is_some(),
    };
    decider
        .persist()
        .dossier()
        .last_refusals(asked, since, &requests)
        .await
}

async fn would_be_refused_again(
    persist: &PersistHandle,
    past: &Interjection,
    refused: &HashMap<i64, String>,
) -> bool {
    let Some(before) = refused.get(&past.request_id) else {
        return false;
    };
    interjection::refused_for_its_length(persist, past)
        .await
        .is_some_and(|now| now == *before)
}

async fn askable(persist: &PersistHandle, waiting: &[PastInterjection]) -> Vec<Interjection> {
    let sessions: Vec<i64> = waiting.iter().map(|past| past.session_id).collect();
    let screen = actors::screen(persist, &POLICY, Inputs::with_cap(actors::cap()), &sessions).await;
    waiting
        .iter()
        .filter(|past| screen.acts(past.session_id))
        .filter_map(typed)
        .filter(|past| classifier::typed(&past.text).is_some())
        .collect()
}

fn typed(past: &PastInterjection) -> Option<Interjection> {
    let launcher = past.launcher.as_deref().and_then(Launcher::parse)?;
    let text = strip_harness_scaffold(&past.prompt);
    let request = u64::try_from(past.request_id).unwrap_or_default();
    typed_by_a_person(request, &past.session_id.to_string(), &text).then(|| {
        Interjection::new(
            (past.session_id, past.request_id),
            &text,
            launcher,
            &LaunchedFor::of_stored(past.launched_for.as_ref()),
        )
    })
}
