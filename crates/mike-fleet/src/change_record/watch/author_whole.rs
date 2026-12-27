use std::collections::BTreeSet;

use super::author::{Authorship, Proof, explains_the_change};
use crate::store::persistence::change_record::EditCall;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const MOST_EDITS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wrote {
    pub session: i64,
    pub tool_use_id: i64,
}

fn whole_change_by(
    session: i64,
    calls: &[EditCall],
    (before, after): (Option<&str>, &str),
) -> Option<Wrote> {
    let mut own: Vec<&EditCall> = calls
        .iter()
        .filter(|call| call.session_id == session && call.failed == Some(false))
        .collect();
    own.sort_by_key(|call| (call.ran_from, call.tool_use_id));
    let newest = own.split_off(own.len().saturating_sub(MOST_EDITS));
    let ends = (0..newest.len()).rev();
    ends.flat_map(|end| (0..=end).rev().map(move |start| (start, end)))
        .find(|(start, end)| explains_the_change(&newest[*start..=*end], before, after))
        .map(|(_, end)| Wrote {
            session,
            tool_use_id: newest[end].tool_use_id,
        })
}

pub fn only_editor(calls: &[EditCall], texts: (Option<&str>, &str)) -> Option<Wrote> {
    let sessions: BTreeSet<i64> = calls.iter().map(|call| call.session_id).collect();
    let mut wrote = sessions
        .into_iter()
        .filter_map(|session| whole_change_by(session, calls, texts));
    wrote.next().filter(|_| wrote.next().is_none())
}

pub async fn exact_writer(
    persist: &PersistHandle,
    who: &Authorship,
    calls: &[EditCall],
    texts: Option<(Option<&str>, &str)>,
) -> Result<Option<Wrote>, PersistError> {
    if let Authorship::Proven {
        session,
        tool_use_id,
        by: Proof::WholeText,
    } = who
    {
        let wrote = Wrote {
            session: *session,
            tool_use_id: *tool_use_id,
        };
        let ended_well = persist.fleet().ended_well(*tool_use_id).await?;
        return Ok(ended_well.then_some(wrote));
    }
    Ok(texts.and_then(|texts| only_editor(calls, texts)))
}

#[cfg(test)]
#[path = "author_whole_tests.rs"]
mod tests;
