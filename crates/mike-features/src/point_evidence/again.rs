use super::examples::{
    CARRIED_OUT, FOLLOWED_UP, MEANT, RESTATED, SCOPE_OF_A_CUT, SCOPE_OF_A_PHRASE,
};
use super::{later, sync};
use crate::llm::decisions::learning::NewExample;
use crate::llm::decisions::learning::gather::{Gatherer, earliest};
use crate::llm::decisions::learning::training_set::Example;
use crate::store::persistence::{PersistError, PersistHandle};

const POINTS: &[&str] = &[
    FOLLOWED_UP.point,
    RESTATED.point,
    SCOPE_OF_A_PHRASE.point,
    SCOPE_OF_A_CUT.point,
    MEANT.point,
    CARRIED_OUT.point,
];

async fn asked_again(
    persist: &PersistHandle,
    wanted: &[Example],
) -> Result<Vec<NewExample>, PersistError> {
    let mut found = Vec::new();
    if let Some(since) = earliest(wanted, FOLLOWED_UP.point) {
        found.extend(sync::found_probes(persist, since).await?);
    }
    if let Some(since) = earliest(wanted, RESTATED.point) {
        found.extend(sync::found_directives(persist, since).await?);
    }
    if let Some(since) = earliest(wanted, MEANT.point) {
        found.extend(later::found_meanings(persist, since).await?);
    }
    if let Some(since) = earliest(wanted, CARRIED_OUT.point) {
        found.extend(sync::found_reviews(persist, since).await?);
        found.extend(later::found_replies(persist, since).await?);
    }
    let phrases = [SCOPE_OF_A_PHRASE.point, SCOPE_OF_A_CUT.point];
    let of_phrases = phrases.iter().filter_map(|point| earliest(wanted, point));
    if let Some(since) = of_phrases.min() {
        found.extend(sync::found_excuses(persist, since).await?);
        found.extend(later::found_phrases(persist, since).await?);
    }
    Ok(found)
}

pub fn gatherer() -> Gatherer {
    Gatherer {
        points: POINTS,
        gather: |persist, wanted| Box::pin(asked_again(persist, wanted)),
    }
}
