use std::collections::HashMap;
use std::sync::LazyLock;

use chrono::{DateTime, Duration, Utc};
use dashmap::DashMap;
use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::super::check::{asker, awaits, is_running};
use super::super::check_run::{baseline, completion, is_command};
use super::super::commit::covers;
use super::super::definition::FleetDefinition;
use super::super::events::{EventKind, FleetEvent};
use super::super::seated::Seated;
use super::text;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet::{SeatCheckRow, TreeCheckRow};
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::mailbox::MailboxMessageWithActivity;

const MAIL_PREVIEW_BYTES: usize = 160;
const MAIL_LISTED: usize = 3;
const NEEDED_BYTES: usize = 400;
const PENDING_CHECK_MINUTES: i64 = 30;
const CHANGE_NOTICED_WITHIN: Duration = Duration::seconds(2);

static REFUSALS: LazyLock<DashMap<Uuid, (DateTime<Utc>, String)>> = LazyLock::new(DashMap::new);

pub fn note_report_refusal(session: Uuid, reason: &str) {
    REFUSALS.insert(session, (Utc::now(), reason.to_owned()));
}

fn refusal_after(session: Uuid, last_report_at: Option<DateTime<Utc>>) -> Option<String> {
    let entry = REFUSALS.get(&session)?;
    let (at, reason) = entry.value();
    last_report_at
        .is_none_or(|report| *at > report)
        .then(|| reason.clone())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LastCheck {
    pub passed: bool,
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportStanding {
    #[default]
    NeverFiled,
    AwaitsItsVerdict,
    Passed,
    Failed,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct StopFacts {
    pub seat: String,
    pub task: String,
    pub uncommitted: Vec<String>,
    pub last_change_at: Option<DateTime<Utc>>,
    pub check_passed_after_change: bool,
    pub last_check: Option<LastCheck>,
    pub open_asks: Vec<String>,
    pub check_running: bool,
    pub own_check_running: bool,
    pub own_command_running: Option<String>,
    pub own_agent_running: Option<String>,
    pub done_when: Option<Value>,
    pub last_commit_sha: Option<String>,
    pub last_commit_at: Option<DateTime<Utc>>,
    pub last_report_at: Option<DateTime<Utc>>,
    pub report_filed_awaiting_verdict: bool,
    pub last_report_refusal: Option<String>,
    pub must_report: bool,
    pub report: ReportStanding,
    pub still_needed: Option<String>,
    pub earlier_pushes: i64,
}

impl StopFacts {
    pub fn unchecked_changes(&self) -> bool {
        !self.uncommitted.is_empty() && !self.check_passed_after_change
    }

    pub fn undelivered(&self) -> Option<String> {
        if !self.must_report {
            return None;
        }
        match self.report {
            ReportStanding::NeverFiled => {
                Some(format!("no report for task {} is filed", self.task))
            }
            ReportStanding::Failed => Some(format!(
                "the last report for task {} did not pass and none is filed since{}",
                self.task,
                self.still_needed
                    .as_deref()
                    .map_or_else(String::new, |needed| format!(", which needed: {needed}"))
            )),
            ReportStanding::AwaitsItsVerdict | ReportStanding::Passed => None,
        }
    }

    pub fn state(&self, final_message: &str) -> Value {
        json!({
            "task": self.task,
            "done_when": self.done_when,
            "uncommitted_files": self.uncommitted.len(),
            "check_passed_after_last_change": self.check_passed_after_change,
            "a_check_is_running": self.check_running,
            "open_questions_and_mail_the_seat_sent": self.open_asks,
            "last_commit_sha": self.last_commit_sha,
            "last_commit_at": self.last_commit_at,
            "a_report_is_filed_and_awaits_its_verdict": self.report_filed_awaiting_verdict,
            "last_report_refusal": self.last_report_refusal,
            "the_task_needs_a_report": self.must_report,
            "the_last_report": self.report,
            "still_needed": self.still_needed,
            "times_sent_back_since_it_last_delivered": self.earlier_pushes,
            "final_message": final_message,
        })
    }
}

fn last_check_of(row: Option<TreeCheckRow>) -> Option<LastCheck> {
    row.filter(|r| r.finished_at.is_some()).map(|r| LastCheck {
        passed: r.passed(),
        finished_at: r.finished_at,
    })
}

pub fn passed_after(check: Option<&LastCheck>, change: Option<DateTime<Utc>>) -> bool {
    match (check, change) {
        (Some(check), Some(change)) => {
            check.passed && check.finished_at.is_some_and(|done| done >= change)
        }
        (Some(check), None) => check.passed,
        (None, _) => false,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskRecord {
    pub last_commit_sha: Option<String>,
    pub last_commit_at: Option<DateTime<Utc>>,
    pub last_report_at: Option<DateTime<Utc>>,
    pub report_awaiting_verdict: bool,
    pub report: ReportStanding,
    pub still_needed: Option<String>,
}

fn note_of(event: &FleetEvent) -> Option<&str> {
    event.payload.get("note_uuid").and_then(Value::as_str)
}

pub fn task_record(events: &[FleetEvent]) -> TaskRecord {
    let newest = |kind: EventKind| {
        events
            .iter()
            .filter(|event| event.kind == kind)
            .max_by_key(|event| (event.occurred_at, event.id))
    };
    let commit = newest(EventKind::CommitLanded);
    let report = newest(EventKind::ReportFiled);
    let (standing, still_needed) = report.map_or((ReportStanding::NeverFiled, None), |report| {
        standing_of(report, events)
    });
    TaskRecord {
        last_commit_sha: commit
            .and_then(|event| event.payload.get("sha"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        last_commit_at: commit.map(|event| event.occurred_at),
        last_report_at: report.map(|event| event.occurred_at),
        report_awaiting_verdict: standing == ReportStanding::AwaitsItsVerdict,
        report: standing,
        still_needed,
    }
}

fn standing_of(report: &FleetEvent, events: &[FleetEvent]) -> (ReportStanding, Option<String>) {
    let Some(note) = note_of(report) else {
        return (ReportStanding::AwaitsItsVerdict, None);
    };
    let verdicts: Vec<&FleetEvent> = events
        .iter()
        .filter(|event| event.kind == EventKind::VerdictRecorded && note_of(event) == Some(note))
        .collect();
    let failed = verdicts
        .iter()
        .find(|event| event.payload.get("passed").and_then(Value::as_bool) != Some(true));
    match (verdicts.is_empty(), failed) {
        (true, _) => (ReportStanding::AwaitsItsVerdict, None),
        (false, None) => (ReportStanding::Passed, None),
        (false, Some(event)) => {
            let needed = event
                .payload
                .get("needed")
                .and_then(Value::as_str)
                .filter(|needed| !needed.trim().is_empty())
                .map(|needed| text::head(needed, NEEDED_BYTES).to_owned());
            (ReportStanding::Failed, needed)
        }
    }
}

pub fn unanswered_mail(
    (outbox, inbox): (&[MailboxMessageWithActivity], &[MailboxMessageWithActivity]),
    control: &[Uuid],
) -> Vec<String> {
    let answered = |sent: &MailboxMessageWithActivity| {
        inbox.iter().any(|reply| {
            reply.row.from_session_uuid == Some(sent.row.to_session_uuid)
                && (reply.row.in_reply_to_uuid == Some(sent.row.message_uuid)
                    || reply.row.queued_at > sent.row.queued_at)
        })
    };
    let open: Vec<String> = outbox
        .iter()
        .filter(|sent| {
            control.contains(&sent.row.to_session_uuid) && sent.row.dead_lettered_at.is_none()
        })
        .filter(|sent| !answered(sent))
        .map(|sent| {
            format!(
                "mail to the coordinator or acceptance seat, unanswered: {}",
                text::head(&sent.row.body, MAIL_PREVIEW_BYTES)
            )
        })
        .collect();
    let skip = open.len().saturating_sub(MAIL_LISTED);
    open.into_iter().skip(skip).collect()
}

fn control_sessions(def: &FleetDefinition, session: Uuid) -> Vec<Uuid> {
    [&def.coordinator, &def.acceptance]
        .into_iter()
        .filter_map(|seat| seat.session.as_deref()?.trim().parse::<Uuid>().ok())
        .filter(|control| *control != session)
        .collect()
}

async fn open_asks(
    persist: &PersistHandle,
    def: &FleetDefinition,
    run: &str,
    session: Uuid,
) -> Vec<String> {
    let mut asks: Vec<String> = match persist.launch().open_questions_in_run(run).await {
        Ok(rows) => rows
            .into_iter()
            .filter(|q| q.asker == session)
            .map(|q| q.question)
            .collect(),
        Err(_) => Vec::new(),
    };
    if let Ok(mail) = persist
        .launch()
        .fetch_for_session_with_activity(session)
        .await
    {
        let control = control_sessions(def, session);
        asks.extend(unanswered_mail((&mail.outbox, &mail.inbox), &control));
    }
    asks
}

fn still_pending(started: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    started > now - Duration::minutes(PENDING_CHECK_MINUTES)
}

pub fn check_pending(row: Option<&TreeCheckRow>, now: DateTime<Utc>) -> bool {
    row.is_some_and(|row| row.finished_at.is_none() && still_pending(row.started_at, now))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnChecks {
    pub waiting: bool,
    pub passed_after_change: bool,
    pub last: Option<LastCheck>,
}

fn began(row: &SeatCheckRow) -> DateTime<Utc> {
    row.executing_at.unwrap_or(row.started_at)
}

fn newest_of_each_command<'a>(rows: &'a [SeatCheckRow], run: &str) -> Vec<&'a SeatCheckRow> {
    let reads_the_files =
        |ledger: &str| (ledger == run || is_command(ledger)) && !baseline::is_baseline(ledger);
    let mut newest: HashMap<&str, &SeatCheckRow> = HashMap::new();
    for row in rows {
        if row.finished_at.is_none() || !reads_the_files(&row.run_id) {
            continue;
        }
        let kept = newest.entry(&row.run_id).or_insert(row);
        if began(row) > began(kept) {
            *kept = row;
        }
    }
    let mut each: Vec<&SeatCheckRow> = newest.into_values().collect();
    each.sort_by_key(|row| std::cmp::Reverse(began(row)));
    each
}

pub fn own_checks(rows: &[SeatCheckRow], run: &str, change: Option<DateTime<Utc>>) -> OwnChecks {
    let newest = newest_of_each_command(rows, run);
    let covers_the_change = |row: &SeatCheckRow| match change {
        Some(at) => {
            began(row) >= at - CHANGE_NOTICED_WITHIN
                && row.finished_at.is_some_and(|done| done >= at)
        }
        None => newest.first().is_some_and(|last| began(row) >= began(last)),
    };
    let covering: Vec<bool> = newest
        .iter()
        .filter(|row| covers_the_change(row))
        .map(|row| row.exit_code == Some(0))
        .collect();
    OwnChecks {
        waiting: rows
            .iter()
            .any(|row| row.finished_at.is_none() && completion::alive(&row.run_id)),
        passed_after_change: !covering.is_empty() && covering.iter().all(|passed| *passed),
        last: newest.first().map(|row| LastCheck {
            passed: row.exit_code == Some(0),
            finished_at: row.finished_at,
        }),
    }
}

async fn own_checks_of(
    persist: &PersistHandle,
    run: &str,
    (seat, session): (&str, Uuid),
    change: Option<DateTime<Utc>>,
) -> OwnChecks {
    let rows = persist
        .fleet()
        .seat_tree_checks(run, seat)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%run, seat, %error, "fleet stop check: the seat's checks could not be read");
            Vec::new()
        });
    let own = own_checks(&rows, run, change);
    OwnChecks {
        waiting: own.waiting || awaits(run, session),
        ..own
    }
}

pub async fn awaits_own_check(persist: &PersistHandle, run: &str, seat: (&str, Uuid)) -> bool {
    own_checks_of(persist, run, seat, None).await.waiting
}

async fn earlier_pushes(persist: &PersistHandle, session: Uuid, record: &TaskRecord) -> i64 {
    let delivered = record.last_commit_at.max(record.last_report_at);
    persist
        .fleet()
        .pushes_since(session, delivered)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(session_id = %session, %error, "fleet stop check: the earlier times the seat was sent back could not be read");
            0
        })
}

async fn last_change(
    persist: &PersistHandle,
    run: &str,
    dirty: &[String],
) -> Option<DateTime<Utc>> {
    persist
        .fleet()
        .newest_tree_change(run, dirty)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%run, %error, "fleet stop check: the seat's newest change could not be read");
            None
        })
}

pub async fn gather(
    persist: &PersistHandle,
    (def, seated): (&FleetDefinition, &Seated),
    run: &str,
    session: Uuid,
) -> Option<StopFacts> {
    let task = seated.task_of(session)?.to_owned();
    let who = asker(def, seated, session)?;
    let dirty: Vec<String> = super::super::commit::changed_paths(&def.repo)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|path| who.everything || covers(&who.owned, path))
        .collect();
    let last_change_at = last_change(persist, run, &dirty).await;
    let latest = persist.fleet().latest_tree_check(run).await.ok().flatten();
    let pending = check_pending(latest.as_ref(), Utc::now());
    let runs_check = last_check_of(latest);
    let own = own_checks_of(persist, run, (&who.seat, session), last_change_at).await;
    let own_passed = !dirty.is_empty() && own.passed_after_change;
    let record = match persist.fleet().fleet_events_for_task(run, &task).await {
        Ok(events) => task_record(&events),
        Err(_) => TaskRecord::default(),
    };
    let done_when = def
        .tasks
        .get(&task)
        .and_then(|t| t.done_when.as_ref())
        .and_then(|d| serde_json::to_value(d).ok());
    let earlier_pushes = earlier_pushes(persist, session, &record).await;
    Some(StopFacts {
        must_report: def.tasks.get(&task).is_some_and(|t| !t.criteria.is_empty()),
        report: record.report,
        still_needed: record.still_needed.clone(),
        earlier_pushes,
        seat: who.seat,
        check_passed_after_change: own_passed || passed_after(runs_check.as_ref(), last_change_at),
        task,
        uncommitted: dirty,
        last_change_at,
        last_check: own.last.or(runs_check),
        open_asks: open_asks(persist, def, run, session).await,
        check_running: is_running(run) || pending || own.waiting,
        own_check_running: own.waiting,
        own_command_running: None,
        own_agent_running: None,
        done_when,
        last_commit_sha: record.last_commit_sha,
        last_commit_at: record.last_commit_at,
        last_report_at: record.last_report_at,
        report_filed_awaiting_verdict: record.report_awaiting_verdict,
        last_report_refusal: refusal_after(session, record.last_report_at),
    })
}

#[cfg(test)]
#[path = "stop_facts_tests.rs"]
mod tests;
