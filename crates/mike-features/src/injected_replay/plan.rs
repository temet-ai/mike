use std::collections::{BTreeSet, HashMap, HashSet};

use super::attempts::Attempt;
use super::place::{History, after_message, identity_at};
use super::splice::{
    InjectedBlocks, MessagesShape, answers_a_tool_call, has_role, identity, is_user,
};

#[derive(Default)]
pub struct Plan {
    pub blocks: Vec<(usize, InjectedBlocks)>,
    pub settled: Vec<InjectedBlocks>,
    pub sent_bare: Vec<u64>,
    pub tried_again: bool,
}

struct Said<'r> {
    index: usize,
    anywhere: u64,
    exact: Option<u64>,
    after_reply: Option<u64>,
    block: Option<&'r InjectedBlocks>,
}

pub fn plan(
    parsed: &MessagesShape<'_>,
    records: &HashMap<u64, InjectedBlocks>,
    unanswered: Option<&Attempt>,
) -> Plan {
    let mut said = said_by_the_user(parsed, records);
    keep_only_the_last_of_each_block(&mut said);
    let mut settled = Vec::new();
    let mut new_messages = 0;
    if parsed.continued().is_none() {
        settled.extend(place_on_the_newest(&mut said, unanswered));
        settled.extend(place_by(&mut said, records, |m| m.after_reply));
        settled.extend(place_by(&mut said, records, |m| Some(m.anywhere)));
        new_messages = said.len().saturating_sub(1);
    }
    let sent_bare = said[new_messages..]
        .iter()
        .filter(|message| message.block.is_none())
        .flat_map(|message| [Some(message.anywhere), message.after_reply])
        .flatten()
        .filter(|identity| records.contains_key(identity))
        .collect();
    Plan {
        tried_again: said.last().is_some_and(|newest| {
            newest.exact.is_some() && unanswered.is_some_and(|sent| sent.exact == newest.exact)
        }),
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
    let mut history = History::starting_with(parsed.opening());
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

fn place_on_the_newest<'r>(
    said: &mut [Said<'r>],
    unanswered: Option<&'r Attempt>,
) -> Option<InjectedBlocks> {
    let attempt = unanswered?;
    let newest = said.last_mut()?;
    let another_reply = attempt.after_reply.is_some() && attempt.after_reply != newest.after_reply;
    if newest.block.is_some() || newest.anywhere != attempt.words || another_reply {
        return None;
    }
    newest.block = Some(&attempt.block);
    newest.exact.map(|identity| attempt.block.at(identity))
}

fn place_by<'r>(
    said: &mut [Said<'r>],
    records: &'r HashMap<u64, InjectedBlocks>,
    key: fn(&Said<'r>) -> Option<u64>,
) -> Vec<InjectedBlocks> {
    let keys: BTreeSet<u64> = said.iter().filter_map(key).collect();
    let mut settled = Vec::new();
    for wanted in keys {
        let Some(record) = records.get(&wanted) else {
            continue;
        };
        let Some(at) = last_earlier_one(said, |m| key(m) == Some(wanted), record) else {
            continue;
        };
        said[at].block = Some(record);
        settled.extend(said[at].exact.map(|identity| record.at(identity)));
    }
    settled
}

fn last_earlier_one<'r>(
    said: &[Said<'r>],
    fits: impl Fn(&Said<'r>) -> bool,
    record: &InjectedBlocks,
) -> Option<usize> {
    let newest = said.len().checked_sub(1)?;
    let mut found = None;
    for (at, message) in said.iter().enumerate().filter(|(_, message)| fits(message)) {
        match message.block {
            Some(block) if block.tail() == record.tail() => return None,
            None if at != newest => found = Some(at),
            _ => {}
        }
    }
    found
}
