use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;

use crate::store::persistence::{PersistError, PersistHandle};

pub type Collect =
    for<'a> fn(&'a PersistHandle) -> Pin<Box<dyn Future<Output = Collected> + Send + 'a>>;

static COLLECT: OnceLock<Collect> = OnceLock::new();

const NOT_COLLECTED: &str = "no source was read for this point";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Collected {
    read: BTreeSet<&'static str>,
    failed: BTreeMap<&'static str, String>,
    errors: Vec<String>,
}

impl Collected {
    pub fn source(
        &mut self,
        name: &str,
        points: &'static [&'static str],
        result: Result<(), PersistError>,
    ) {
        match result {
            Ok(()) => self.read.extend(points),
            Err(error) => {
                let why = format!("{name} could not be read");
                for point in points {
                    self.failed.entry(point).or_insert_with(|| why.clone());
                }
                self.errors.push(format!("evidence from {name}: {error}"));
            }
        }
    }

    pub fn missing_at(&self, point: &str) -> Option<&str> {
        match self.failed.get(point) {
            Some(why) => Some(why),
            None if self.read.contains(point) => None,
            None => Some(NOT_COLLECTED),
        }
    }

    pub fn errors(&self) -> &[String] {
        &self.errors
    }
}

pub fn install(collect: Collect) {
    COLLECT.get_or_init(|| collect);
}

pub(super) async fn collect(persist: &PersistHandle) -> Collected {
    match COLLECT.get() {
        Some(collect) => collect(persist).await,
        None => Collected {
            errors: vec!["decision evidence sources were never installed".to_owned()],
            ..Collected::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn broken() -> Result<(), PersistError> {
        Err(PersistError::DataInvariant("no such column".to_owned()))
    }

    #[test]
    fn a_failed_source_stops_only_the_points_it_feeds() {
        let mut collected = Collected::default();
        collected.source("turns", &["turn_judge"], Ok(()));
        collected.source("fleet", &["fleet_triage", "leaf_judge"], broken());

        assert_eq!(collected.missing_at("turn_judge"), None);
        assert_eq!(
            collected.missing_at("leaf_judge"),
            Some("fleet could not be read")
        );
        assert_eq!(collected.errors().len(), 1);
    }

    #[test]
    fn a_point_with_two_sources_needs_both_in_either_order() {
        for failing_first in [true, false] {
            let mut collected = Collected::default();
            let results = if failing_first {
                [broken(), Ok(())]
            } else {
                [Ok(()), broken()]
            };
            for (name, result) in ["events", "reviews"].into_iter().zip(results) {
                collected.source(name, &["probe_session"], result);
            }
            assert!(collected.missing_at("probe_session").is_some());
        }
    }

    #[test]
    fn a_point_no_source_names_is_never_whole() {
        assert_eq!(
            Collected::default().missing_at("turn_judge"),
            Some(NOT_COLLECTED)
        );
    }
}
