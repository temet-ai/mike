use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use crate::analysis::exchange::{
    Exchange, MAY_OVERLAP, request_state, sources, turns_before, with_turn_end,
};
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ByRule, ItemEffect, Trace, keys::message_key};
use crate::llm::decisions::{Answer, Question};
use crate::steerer::prod_point::about_this_call_only;
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::reply_links::{self as stored, EARLIER, LATER, NEITHER, ToAsk};
use crate::store::persistence::{PersistError, PersistHandle};

pub const LINK_SET: &str = "correction_link_v1";
pub const ANSWERS_TURN: &str = "answers_turn";
pub const SURE_AT: f64 = 0.8;

const CONSUMER: &str = "reply_links";
const LINKED: &str = "link";
const NOTHING_DONE: &str = "none";
const BY_THE_ORDER: &str = "order_of_the_messages";
const BY_A_QUOTE: &str = "quoted_answer";

const LOOKS_BACK: Duration = Duration::days(45);
const ASKS_ABOUT: Duration = Duration::days(3);
const MOST_READ: i64 = 2_000;
const MOST_ASKED: i64 = 200;
const MOST_SESSIONS: i64 = 100;

const EXCHANGES: [(&str, &str); 3] = [
    (
        LATER,
        "It is about what `the_later_exchange` asked, did or answered.",
    ),
    (
        EARLIER,
        "It is about what `the_earlier_exchange` asked, did or answered.",
    ),
    (
        NEITHER,
        "It is about neither. It starts something new, or talks about something else.",
    ),
];

pub fn questions() -> BTreeMap<String, Question> {
    let asked = choice(
        "A person sent `operator_next_message` into a session. `the_earlier_exchange` and `the_later_exchange` both came before it, and `how_it_came` says when it arrived. Which of them is the message about? Go by what the message says.",
        &EXCHANGES,
    );
    BTreeMap::from([(ANSWERS_TURN.to_owned(), asked)])
}

fn in_words(seconds: f32) -> String {
    let (count, unit) = match seconds {
        few if few < 90.0 => (few, "seconds"),
        some if some < 5_400.0 => (some / 60.0, "minutes"),
        many => (many / 3_600.0, "hours"),
    };
    format!("{count:.0} {unit}")
}

fn how_it_came(link: &stored::Link) -> String {
    match link.seconds_after {
        _ if link.may_overlap() => MAY_OVERLAP.to_owned(),
        Some(seconds) => format!("It arrived {} after the last answer.", in_words(seconds)),
        None => "When the last answer ended is not known.".to_owned(),
    }
}

fn told(exchange: Option<&Exchange>) -> Value {
    exchange.map_or(Value::Null, |exchange| {
        with_turn_end(request_state(&exchange.turn()), &exchange.closing())
    })
}

pub fn state(asked: &ToAsk, exchanges: &HashMap<i64, Exchange>) -> Value {
    let of = |turn: Option<i64>| told(turn.and_then(|turn| exchanges.get(&turn)));
    json!({
        "operator_next_message": asked.text,
        "the_later_exchange": of(asked.link.later_turn_id),
        "the_earlier_exchange": of(asked.link.earlier_turn_id),
        "how_it_came": how_it_came(&asked.link),
        "seconds_after_the_last_answer": asked.link.seconds_after,
    })
}

fn acted_on(asked: &Asked) -> Option<String> {
    let (says, share) = asked.choice(ANSWERS_TURN)?;
    (share >= SURE_AT).then(|| says.to_owned())
}

fn by_the_text(link: &stored::Link) -> ByRule {
    let answers = link
        .read_as
        .iter()
        .map(|says| {
            let answer = Answer::Choice {
                choice: says.clone(),
                probabilities: BTreeMap::from([(says.clone(), 1.0)]),
                confidence: None,
            };
            (ANSWERS_TURN.to_owned(), answer)
        })
        .collect();
    ByRule {
        rule: if link.is_quoted {
            BY_A_QUOTE
        } else {
            BY_THE_ORDER
        },
        answers,
    }
}

fn turns_shown(link: &stored::Link, exchanges: &HashMap<i64, Exchange>) -> Vec<i64> {
    let candidates = [link.later_turn_id, link.earlier_turn_id];
    let shown = candidates.into_iter().flatten();
    let mut turns: Vec<i64> = shown
        .filter_map(|turn| exchanges.get(&turn))
        .flat_map(|exchange| {
            let before = turns_before(&exchange.turn());
            std::iter::once(exchange.turn_id).chain(before)
        })
        .collect();
    turns.sort_unstable();
    turns.dedup();
    turns
}

fn subject(link: &stored::Link, shown: &[i64]) -> DecisionSubject {
    DecisionSubject {
        session_id: Some(link.session_id),
        request_id: Some(link.message_id),
        trace: Trace {
            subject_key: message_key(Some(link.message_id), None, None),
            sources: sources(shown.iter().copied()),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

struct Due<'a> {
    decider: &'a Decider,
    link: &'a stored::Link,
    state: Value,
    questions: &'a BTreeMap<String, Question>,
    about: DecisionSubject,
}

impl Due<'_> {
    fn settled(&self, linked_as: Option<String>) -> stored::Asked {
        stored::Asked {
            message_id: self.link.message_id,
            linked_as,
        }
    }

    async fn by_the_text(&self) -> stored::Asked {
        let by = by_the_text(self.link);
        let asked =
            self.decider
                .settled_by_rule(LINK_SET, &self.state, self.questions, &self.about, by);
        self.mark(&asked, None).await;
        self.settled(None)
    }

    async fn by_the_model(&self) -> Result<stored::Asked, Asked> {
        let asked = self
            .decider
            .ask(
                LINK_SET,
                self.state.clone(),
                self.questions.clone(),
                self.about.clone(),
                json!({ "sure_at": SURE_AT }),
            )
            .await;
        let linked = acted_on(&asked);
        self.mark(&asked, linked.as_deref()).await;
        if asked.next_would_fail() {
            return Err(asked);
        }
        Ok(self.settled(linked))
    }

    async fn mark(&self, asked: &Asked, linked: Option<&str>) {
        let link = self.link;
        let says = linked.or(link.read_as.as_deref());
        let action = if linked.is_some() {
            LINKED
        } else {
            NOTHING_DONE
        };
        let effect = ItemEffect {
            effective: says.map(Value::from),
            destination: Some(format!("request:{}", link.message_id)),
            ..ItemEffect::new(ANSWERS_TURN, CONSUMER, action)
        };
        let composed = asked.composed(json!({ "says": says, "open_because": link.open_because }));
        self.decider
            .mark_items(asked, composed, action, &[effect])
            .await;
    }
}

async fn ask(decider: &Decider, now: DateTime<Utc>) -> Result<(), PersistError> {
    let dossier = decider.persist().dossier();
    let waiting = dossier.links_to_ask(now - ASKS_ABOUT, MOST_ASKED).await?;
    let mut turns: Vec<(i64, Option<i64>)> = waiting
        .iter()
        .flat_map(|asked| [asked.link.later_turn_id, asked.link.earlier_turn_id])
        .flatten()
        .map(|turn| (turn, None))
        .collect();
    turns.sort_unstable();
    turns.dedup();
    let exchanges = dossier.exchanges(&turns).await?;
    let questions = questions();
    let mut settled = Vec::new();
    let mut is_reached = true;
    for waits in &waiting {
        let link = &waits.link;
        let due = Due {
            decider,
            link,
            state: state(waits, &exchanges),
            questions: &questions,
            about: subject(link, &turns_shown(link, &exchanges)),
        };
        if !link.is_open() {
            settled.push(due.by_the_text().await);
        } else if is_reached {
            match due.by_the_model().await {
                Ok(done) => settled.push(done),
                Err(unanswered) => is_reached = about_this_call_only(&unanswered),
            }
        }
    }
    dossier.links_were_asked(&settled, Utc::now()).await
}

pub async fn relinked_sessions(
    persist: &PersistHandle,
    decider: Option<&Decider>,
    now: DateTime<Utc>,
) -> Result<Vec<i64>, PersistError> {
    let dossier = persist.dossier();
    let since = now - LOOKS_BACK;
    dossier
        .link_new_messages(None, (since, MOST_READ), now)
        .await?;
    if let Some(decider) = decider {
        ask(decider, now).await?;
    }
    dossier.links_follow_the_operator(now).await?;
    dossier
        .sessions_linked_after_their_facts(since, MOST_SESSIONS)
        .await
}

#[cfg(test)]
#[path = "link_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "link_answers_tests.rs"]
mod answers_tests;
