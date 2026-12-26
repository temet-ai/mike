use std::sync::LazyLock;
use std::time::{Duration, Instant};

use mike_base::bounded_map::BoundedMap;

use crate::lesson_evidence::reviews;
use crate::store::persistence::PersistHandle;

const SESSIONS: usize = 4_096;
const WITHIN: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone)]
struct Told {
    typed: String,
    names: Vec<String>,
    at: Instant,
}

static LAST_TOLD: LazyLock<BoundedMap<String, Told>> = LazyLock::new(|| BoundedMap::new(SESSIONS));

pub(super) fn told(session: &str, typed: &str, names: &[String], at: Instant) {
    let told = Told {
        typed: typed.to_owned(),
        names: names.to_vec(),
        at,
    };
    LAST_TOLD.insert(session.to_owned(), told);
}

pub(super) fn meant(session: &str, recalled: &[String], now: Instant) -> Option<(String, String)> {
    let [topic] = recalled else {
        return None;
    };
    let told = LAST_TOLD.get(&session.to_owned())?;
    let soon = now.saturating_duration_since(told.at) < WITHIN;
    (soon && told.names.contains(topic)).then(|| (told.typed, topic.clone()))
}

pub(super) fn keep(persist: &PersistHandle, project: i64, session: &str, recalled: &[String]) {
    let Some((typed, topic)) = meant(session, recalled, Instant::now()) else {
        return;
    };
    LAST_TOLD.remove(&session.to_owned());
    let (persist, session) = (persist.clone(), session.to_owned());
    tokio::spawn(async move {
        if let Err(error) = reviews::retried(&persist, project, &typed, &topic, &session).await {
            tracing::warn!(%error, "recall: the topic a session meant could not be kept");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn topics(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn one_of_the_named_topics_recalled_soon_after_is_what_was_meant() {
        let at = Instant::now();
        let offered = topics(&["deploys", "deploy-safety"]);
        told("retry-one", "deploy-safeties", &offered, at);
        let soon = at + Duration::from_secs(60);
        assert_eq!(
            meant("retry-one", &topics(&["deploy-safety"]), soon),
            Some(("deploy-safeties".to_owned(), "deploy-safety".to_owned()))
        );
        assert_eq!(meant("retry-other", &topics(&["deploys"]), soon), None);
    }

    #[test]
    fn a_late_another_or_a_second_topic_leaves_the_meaning_open() {
        let at = Instant::now();
        told("retry-open", "deploy-safeties", &topics(&["deploys"]), at);
        let recalled = topics(&["deploys"]);
        assert_eq!(meant("retry-open", &recalled, at + WITHIN), None);
        assert_eq!(meant("retry-open", &topics(&["tests"]), at), None);
        assert_eq!(
            meant("retry-open", &topics(&["deploys", "tests"]), at),
            None
        );
    }
}
