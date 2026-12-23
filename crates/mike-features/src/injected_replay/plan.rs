use std::collections::{BTreeSet, HashMap, HashSet};

use super::place::{History, after_message, identity_at};
use super::splice::{
    InjectedBlocks, MessagesShape, answers_a_tool_call, has_role, identity, is_user,
};

#[derive(Default)]
pub struct Plan {
    pub blocks: Vec<(usize, InjectedBlocks)>,
    pub settled: Vec<InjectedBlocks>,
    pub sent_bare: Vec<u64>,
}

struct Said<'r> {
    index: usize,
    anywhere: u64,
    exact: Option<u64>,
    after_reply: Option<u64>,
    block: Option<&'r InjectedBlocks>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    Past,
    PastThenNewest,
}

pub fn plan(parsed: &MessagesShape<'_>, records: &HashMap<u64, InjectedBlocks>) -> Plan {
    let whole = parsed.continued().is_none();
    let mut said = said_by_the_user(parsed, records);
    keep_only_the_last_of_each_block(&mut said);
    let mut settled = Vec::new();
    if whole {
        settled = place_by(&mut said, records, |m| m.after_reply, Reach::PastThenNewest);
        settled.extend(place_by(
            &mut said,
            records,
            |m| Some(m.anywhere),
            Reach::Past,
        ));
    }
    let first_new = if whole {
        said.len().saturating_sub(1)
    } else {
        0
    };
    let sent_bare = said[first_new..]
        .iter()
        .filter(|message| message.block.is_none() && records.contains_key(&message.anywhere))
        .map(|message| message.anywhere)
        .collect();
    Plan {
        blocks: said
            .iter()
            .filter_map(|message| Some((message.index, message.block?.clone())))
            .collect(),
        settled,
        sent_bare,
    }
}

fn said_by_the_user<'r>(
    parsed: &MessagesShape<'_>,
    records: &'r HashMap<u64, InjectedBlocks>,
) -> Vec<Said<'r>> {
    let thread = parsed.continued();
    let after_id = thread
        .as_ref()
        .and_then(|thread| thread.previous_message_id.as_deref())
        .map(after_message);
    let mut history = History::default();
    let mut said = Vec::new();
    for (index, message) in parsed.messages.iter().enumerate() {
        if has_role(message, "assistant") {
            history.answered_with(message);
        }
        let Some(anywhere) = is_user(message).then(|| identity(message)).flatten() else {
            continue;
        };
        let (exact, after_reply) = if answers_a_tool_call(message) {
            (Some(anywhere), None)
        } else if thread.is_some() {
            (after_id.map(|place| identity_at(anywhere, place)), None)
        } else {
            (
                Some(identity_at(anywhere, history.at(index))),
                history
                    .after_reply()
                    .map(|place| identity_at(anywhere, place)),
            )
        };
        said.push(Said {
            index,
            anywhere,
            exact,
            after_reply,
            block: exact.and_then(|identity| records.get(&identity)),
        });
    }
    said
}

fn keep_only_the_last_of_each_block(said: &mut [Said<'_>]) {
    let mut placed = HashSet::new();
    for message in said.iter_mut().rev() {
        message.block = message.block.filter(|block| placed.insert(block.identity));
    }
}

fn place_by<'r>(
    said: &mut [Said<'r>],
    records: &'r HashMap<u64, InjectedBlocks>,
    key: fn(&Said<'r>) -> Option<u64>,
    reach: Reach,
) -> Vec<InjectedBlocks> {
    let keys: BTreeSet<u64> = said.iter().filter_map(key).collect();
    let mut settled = Vec::new();
    for wanted in keys {
        let Some(record) = records.get(&wanted) else {
            continue;
        };
        let Some(at) = where_it_went(said, |m| key(m) == Some(wanted), record, reach) else {
            continue;
        };
        said[at].block = Some(record);
        settled.extend(said[at].exact.map(|identity| record.at(identity)));
    }
    settled
}

fn where_it_went<'r>(
    said: &[Said<'r>],
    fits: impl Fn(&Said<'r>) -> bool,
    record: &InjectedBlocks,
    reach: Reach,
) -> Option<usize> {
    let newest = said.len().checked_sub(1)?;
    let mut free = Vec::new();
    for (at, message) in said.iter().enumerate().filter(|(_, message)| fits(message)) {
        match message.block {
            Some(block) if block.tail() == record.tail() => return None,
            Some(_) => {}
            None => free.push(at),
        }
    }
    free.iter()
        .rfind(|at| **at != newest)
        .or_else(|| free.last().filter(|_| reach == Reach::PastThenNewest))
        .copied()
}
