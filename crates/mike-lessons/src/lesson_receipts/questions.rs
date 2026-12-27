use std::collections::HashSet;

use super::obligation::Checkable;
use super::settle;
use super::store::Wanted;

pub(super) const PHRASE: &str = "phrase";
pub(super) const OPENING: &str = "opening";
pub(super) const NAMES: &str = "names";

#[derive(Default)]
pub(super) struct Questions {
    pub calls: Vec<(i64, String)>,
    pub mentions: Vec<Wanted>,
}

impl Questions {
    pub(super) fn lesson(&mut self, key: i64, checkable: &Checkable, said_in: &'static str) {
        for obligation in &checkable.obligations {
            self.calls
                .push((key, obligation.action.needle().to_owned()));
            self.mention(key, said_in, obligation.action.phrase());
        }
        if let Some(moment) = &checkable.moment {
            for needle in moment.needles() {
                self.calls.push((key, needle.to_owned()));
            }
            self.mention(key, moment.kind(), moment.seen_by());
        }
        if let Some(names) = checkable.names_pattern() {
            self.mention(key, NAMES, names);
        }
    }

    pub(super) fn card(&mut self, key: i64, slug: &str) {
        for tool in settle::CARD_WRITES.iter().chain([&settle::CARD_READ]) {
            self.calls.push((key, (*tool).to_owned()));
        }
        self.mention(key, PHRASE, slug.to_owned());
    }

    fn mention(&mut self, key: i64, kind: &'static str, text: String) {
        self.mentions.push(Wanted { key, kind, text });
    }

    pub(super) fn unique(mut self) -> Self {
        let mut asked = HashSet::new();
        self.calls.retain(|call| asked.insert(call.clone()));
        let mut asked = HashSet::new();
        self.mentions.retain(|one| asked.insert(one.clone()));
        self
    }
}
