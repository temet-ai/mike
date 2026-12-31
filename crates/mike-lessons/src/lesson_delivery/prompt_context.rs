use tokio::sync::RwLock;
use uuid::Uuid;

use super::worked_example::Now;
use crate::llm::decisions::text::tail_chars;
use crate::memory_keeper::resolve_text::typed_words;
use crate::store::RequestStore;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::session_prompts::Exchange;

const EARLIER_CHARS: usize = 600;

#[derive(Debug, Default, Clone)]
pub struct PromptContext {
    pub earlier_ask: String,
    pub last_action: String,
}

impl PromptContext {
    pub async fn before_a_prompt(
        store: &RwLock<RequestStore>,
        persist: Option<&PersistHandle>,
        session: Uuid,
    ) -> Self {
        let exchanges = store.read().await.last_exchanges(&session.to_string());
        match Self::said_last(&exchanges) {
            Some(known) => known,
            None => Self::load(persist, session).await,
        }
    }

    pub async fn before_a_step(
        store: &RwLock<RequestStore>,
        persist: Option<&PersistHandle>,
        session: Uuid,
    ) -> Self {
        let [_running, before] = store.read().await.last_exchanges(&session.to_string());
        match Self::said_last(&[before]) {
            Some(known) => known,
            None => Self::load(persist, session).await,
        }
    }

    fn said_last(newest_first: &[Exchange]) -> Option<Self> {
        let reply = newest_first
            .iter()
            .map(|exchange| exchange.reply.as_str())
            .find(|reply| !reply.is_empty())?;
        let ask = newest_first
            .iter()
            .map(|exchange| typed_words(&exchange.prompt))
            .find(|ask| !ask.is_empty())
            .unwrap_or_default();
        Some(Self::from_turn(&ask, reply))
    }

    async fn load(persist: Option<&PersistHandle>, session: Uuid) -> Self {
        let Some(persist) = persist else {
            return Self::default();
        };
        match persist.lessons().latest_turn_texts(session).await {
            Ok(Some((ask, answer))) => Self::from_turn(&ask, &answer),
            Ok(None) => Self::default(),
            Err(error) => {
                tracing::warn!(%error, "earlier turn unavailable; matching lessons by the prompt alone");
                Self::default()
            }
        }
    }

    pub fn from_turn(ask: &str, answer: &str) -> Self {
        Self {
            earlier_ask: tail_chars(&typed_words(ask), EARLIER_CHARS).to_owned(),
            last_action: tail_chars(answer.trim(), EARLIER_CHARS).to_owned(),
        }
    }

    pub fn now<'a>(&'a self, prompt: &'a str) -> Now<'a> {
        Now {
            prompt,
            earlier: &self.earlier_ask,
            last_reply: &self.last_action,
            done: "",
        }
    }

    pub fn query(&self, prompt: &str) -> String {
        let typed = typed_words(prompt);
        [
            self.earlier_ask.as_str(),
            self.last_action.as_str(),
            typed.as_str(),
        ]
        .into_iter()
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::{Exchange, PromptContext};

    fn exchange(prompt: &str, reply: &str) -> Exchange {
        Exchange {
            prompt: prompt.to_owned(),
            reply: reply.to_owned(),
        }
    }

    #[test]
    fn said_last_takes_the_newest_ask_a_person_typed_and_the_newest_reply() {
        let mail = "Mail from mike: the build is done.";
        let cases = [
            (
                [exchange("push it", "Pushed."), exchange("fix it", "Fixed.")],
                ("push it", "Pushed."),
            ),
            (
                [exchange("push it", ""), exchange("fix it", "Fixed.")],
                ("push it", "Fixed."),
            ),
            (
                [exchange(mail, "Noted."), exchange("fix it", "Fixed.")],
                ("fix it", "Noted."),
            ),
        ];
        for (exchanges, (ask, reply)) in cases {
            let context = PromptContext::said_last(&exchanges).unwrap_or_default();
            assert_eq!(context.earlier_ask, ask);
            assert_eq!(context.last_action, reply);
        }
    }

    #[test]
    fn said_last_is_unknown_while_no_reply_is_held() {
        assert!(
            PromptContext::said_last(&[exchange("push it", ""), Exchange::default()]).is_none()
        );
    }

    #[test]
    fn query_puts_the_prompt_after_the_earlier_turn() {
        let context = PromptContext::from_turn("make the images", " Made three. ");
        assert_eq!(
            context.query("redo it"),
            "make the images\nMade three.\nredo it"
        );
    }

    #[test]
    fn query_without_an_earlier_turn_is_the_prompt() {
        assert_eq!(PromptContext::default().query("redo it"), "redo it");
    }
}
