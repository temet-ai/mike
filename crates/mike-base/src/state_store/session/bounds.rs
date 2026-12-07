use std::collections::BTreeSet;

use chrono::{DateTime, Utc};

use super::{Inner, SessionMemos};
use crate::state_store::rows::MemoKind;

#[derive(Default)]
pub(super) struct Expiry {
    due: BTreeSet<(DateTime<Utc>, String, MemoKind, String)>,
}

impl Expiry {
    pub fn note(&mut self, at: DateTime<Utc>, session: &str, kind: MemoKind, subkey: &str) {
        self.due
            .insert((at, session.to_owned(), kind, subkey.to_owned()));
    }

    pub fn due(&mut self, now: DateTime<Utc>) -> Vec<(String, MemoKind, String)> {
        let mut out = Vec::new();
        while let Some(first) = self.due.first() {
            if first.0 > now {
                break;
            }
            if let Some((_, session, kind, subkey)) = self.due.pop_first() {
                out.push((session, kind, subkey));
            }
        }
        out
    }
}

impl SessionMemos {
    pub(super) fn note_replay(&self, inner: &mut Inner, session: &str) {
        let pushed_out = inner.replays.push(session.to_owned(), ());
        let Some((other, ())) = pushed_out.filter(|(key, ())| key != session) else {
            return;
        };
        if let Some(entry) = inner.sessions.peek_mut(&other) {
            entry
                .memos
                .retain(|(kind, _), _| *kind != MemoKind::FilterReplay);
            entry.primed = false;
        }
    }
}
