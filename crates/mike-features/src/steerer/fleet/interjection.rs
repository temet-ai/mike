use tracing::debug;

use crate::analysis::exchange::Exchange;
use crate::llm::decisions::point::Decider;
use crate::session_state::interjection::is_interjection;
use crate::session_state::{LaunchedFor, Launcher};
use crate::steerer::correction_classifier::{
    self as classifier, InterjectionContext, Message, Reading,
};
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interjection {
    pub session_db_id: i64,
    pub request_id: i64,
    pub text: String,
    pub context: InterjectionContext,
}

impl Interjection {
    pub fn new(
        (session_db_id, request_id): (i64, i64),
        text: &str,
        launcher: Launcher,
        launched_for: &LaunchedFor,
    ) -> Self {
        Self {
            session_db_id,
            request_id,
            text: text.trim().to_owned(),
            context: InterjectionContext {
                stage: stage_line(launcher, launched_for),
            },
        }
    }

    fn about<'a>(&'a self, exchange: &'a Exchange) -> Message<'a> {
        Message {
            session_db_id: self.session_db_id,
            request_id: self.request_id,
            operator_text: &self.text,
            exchange,
            interjection: Some(&self.context),
        }
    }
}

async fn exchange_of(persist: &PersistHandle, interjection: &Interjection) -> Exchange {
    let said = classifier::Said {
        session_id: interjection.session_db_id,
        message_id: interjection.request_id,
        text: &interjection.text,
    };
    classifier::turn_the_message_answers(persist, said)
        .await
        .exchange()
        .unwrap_or_default()
}

pub async fn refused_for_its_length(
    persist: &PersistHandle,
    interjection: &Interjection,
) -> Option<String> {
    let exchange = exchange_of(persist, interjection).await;
    classifier::refused_for_its_length(&interjection.about(&exchange))
}

fn stage_line(launcher: Launcher, launched_for: &LaunchedFor) -> String {
    let work = launched_for
        .phrase()
        .unwrap_or_else(|| "work it did not name".to_owned());
    format!("{} started this session for {work}", launcher.name())
}

pub async fn of_request(
    persist: &PersistHandle,
    (session_db_id, request_id): (i64, i64),
    (launcher, launched_for): (Option<Launcher>, &LaunchedFor),
    text: &str,
) -> Result<Option<Interjection>, PersistError> {
    let Some(launcher) = launcher else {
        return Ok(None);
    };
    let Some(opening) = persist.dossier().turn_opening(request_id).await? else {
        return Ok(None);
    };
    if !is_interjection(Some(launcher), opening.author(), opening.first_of_session) {
        return Ok(None);
    }
    Ok(Some(Interjection::new(
        (session_db_id, request_id),
        text,
        launcher,
        launched_for,
    )))
}

pub async fn record(
    persist: &PersistHandle,
    interjection: &Interjection,
    decider: Option<&Decider>,
) -> Result<Reading, PersistError> {
    let request_id = interjection.request_id;
    let unclassified = persist
        .dossier()
        .record_interjection(request_id, &interjection.text)
        .await?;
    let Some(decider) = decider.filter(|_| unclassified) else {
        return Ok(Reading::default());
    };
    let exchange = exchange_of(persist, interjection).await;
    let reading = classifier::classify(decider, &interjection.about(&exchange)).await;
    match reading.interjection {
        Some(kind) => {
            persist
                .dossier()
                .set_interjection_kind(request_id, kind.code, kind.probability)
                .await?;
        }
        None => debug!(request_id, "interjection recorded without a kind"),
    }
    Ok(reading)
}

pub async fn opened_turn(
    persist: &PersistHandle,
    turn_id: Option<i64>,
) -> Result<bool, PersistError> {
    let Some(turn_id) = turn_id else {
        return Ok(false);
    };
    let opened = persist.dossier().opened_by_interjection(turn_id).await?;
    if opened {
        debug!(
            turn_id,
            reason = "interjection_turn",
            "steerer fleet: the operator opened this turn in a program's session; no steerer runs"
        );
    }
    Ok(opened)
}
