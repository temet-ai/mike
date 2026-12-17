use std::collections::HashMap;

use chrono::{DateTime, Utc};

use super::fold::Shown;
use super::{Assessment, Passed, Place};
use crate::steerer::verifier::trajectory_digest::{ToolCallDetail, take_portion};
use crate::store::persistence::turn_tool_call_reads::TurnToolCallMetaRow;

pub const MAX_LATER: usize = 100;
pub const MAX_ROWS: usize = 500;

#[derive(Clone)]
pub struct Unread {
    pub id: i64,
    pub call: TurnToolCallMetaRow,
    pub detail: ToolCallDetail,
}

#[derive(Debug, Default)]
pub struct Portion {
    pub text: String,
    pub read: Vec<i64>,
    pub shown: Shown,
    pub more: bool,
}

struct Waiting {
    call: i64,
    place: Place,
    after: usize,
}

struct Sorted {
    readable: Vec<Unread>,
    waiting: Vec<Waiting>,
    full: bool,
}

fn place(call: &TurnToolCallMetaRow) -> Place {
    Place {
        request_id: call.request_id,
        ord: call.ord,
    }
}

impl Assessment {
    pub fn due_later(&self, judged: i64) -> Vec<i64> {
        self.later
            .iter()
            .filter(|passed| passed.at != judged)
            .map(|passed| passed.call)
            .collect()
    }

    fn sort(&self, rows: Vec<Unread>, judged: i64) -> Sorted {
        let due = self.due_later(judged);
        let kept = self.later.len() - rows.iter().filter(|row| due.contains(&row.id)).count();
        let mut sorted = Sorted {
            readable: Vec::with_capacity(rows.len()),
            waiting: Vec::new(),
            full: false,
        };
        for row in rows {
            if row.call.has_result || due.contains(&row.id) {
                sorted.readable.push(row);
            } else if kept + sorted.waiting.len() >= MAX_LATER {
                sorted.full = true;
                break;
            } else {
                sorted.waiting.push(Waiting {
                    call: row.id,
                    place: place(&row.call),
                    after: sorted.readable.len(),
                });
            }
        }
        sorted
    }

    pub fn read(
        &mut self,
        rows: Vec<Unread>,
        (judged, judged_at): (i64, DateTime<Utc>),
    ) -> Portion {
        let all_rows = rows.len() < MAX_ROWS;
        let sorted = self.sort(rows, judged);
        let calls: Vec<TurnToolCallMetaRow> =
            sorted.readable.iter().map(|row| row.call.clone()).collect();
        let details: HashMap<String, ToolCallDetail> = sorted
            .readable
            .iter()
            .map(|row| (row.call.tool_id.clone(), row.detail.clone()))
            .collect();
        let taken = take_portion(&calls, &details);
        let cut = taken.calls < calls.len();
        let portion = Portion {
            text: taken.text,
            read: sorted.readable[..taken.calls]
                .iter()
                .map(|row| row.id)
                .collect(),
            shown: Shown {
                requests: calls[..taken.calls]
                    .iter()
                    .map(|call| call.request_id.to_string())
                    .collect(),
                tools: calls[..taken.calls]
                    .iter()
                    .map(|call| call.tool_id.clone())
                    .collect(),
            },
            more: cut || (!all_rows && !sorted.full),
        };
        let passed: Vec<Waiting> = sorted
            .waiting
            .into_iter()
            .filter(|waiting| !cut || waiting.after <= taken.calls)
            .collect();
        let last = calls[..taken.calls]
            .iter()
            .map(place)
            .chain(passed.iter().map(|waiting| waiting.place))
            .max();
        self.through = self.through.max(last.unwrap_or_default());
        self.later
            .retain(|waiting| !portion.read.contains(&waiting.call));
        self.later.extend(passed.iter().map(|waiting| Passed {
            call: waiting.call,
            at: judged,
        }));
        if !portion.more && !sorted.full {
            self.through = self.through.max(Place {
                request_id: judged,
                ord: i32::MAX,
            });
            self.seen_at = self.seen_at.max(judged_at);
        }
        portion
    }
}
