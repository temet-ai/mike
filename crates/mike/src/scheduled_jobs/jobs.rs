use std::time::Duration;

use chrono::Weekday;

use super::alarm::{Alarm, AlarmText};
use super::schedule::{Cadence, Period};
use crate::lessons_settings::meta_memory_loop::MEMORY_REVIEW_ENABLED_KEY;
use crate::settings::meta_scheduled_jobs::{
    DECISION_MODEL_ENABLED_KEY, DECISIONS_LOOP_ENABLED_KEY, KIT_REVIEWS_ENABLED_KEY,
    LEARNING_AUDIT_ENABLED_KEY, LEARNING_PROMOTE_ENABLED_KEY, LESSON_RELATIONS_ENABLED_KEY,
    LESSONS_COMMIT_ENABLED_KEY, USAGE_AUDIT_ENABLED_KEY,
};

pub(crate) struct Job {
    pub(crate) name: &'static str,
    pub(crate) label: &'static str,
    pub(crate) description: &'static str,
    pub(crate) script: &'static str,
    pub(crate) checkout_only: bool,
    pub(crate) mike_command: Option<&'static [&'static str]>,
    pub(super) args: &'static [&'static str],
    pub(super) timeout: Duration,
    pub(super) cadence: Cadence,
    pub(super) nice: u8,
    pub(super) leased: bool,
    pub(super) alarm: Option<Alarm>,
    pub(crate) enabled_key: &'static str,
    pub(crate) enabled_by_default: bool,
    pub(crate) schedule_text: &'static str,
    pub(crate) failure_hint: &'static str,
}

pub(super) const PROMOTE: Job = Job {
    name: "learning_promote",
    label: "Learning promotion",
    description: "Turns accepted lessons into project memories and skills in the project folders on this machine, so Claude Code sessions here find them.",
    script: "scripts/learning-promote",
    checkout_only: false,
    mike_command: Some(&["learning", "promote"]),
    args: &[],
    timeout: Duration::from_secs(15 * 60),
    cadence: Cadence {
        weekday: None,
        hours: &[20, 21, 22, 23, 0, 1, 2, 3],
        minute: 30,
        period: Period::Hour,
    },
    nice: 10,
    leased: false,
    alarm: Some(Alarm {
        exits: &[3, 4],
        text: AlarmText::FilesInReport {
            kept_at: "~/.local/state/mike-learning-promotion/latest.json",
        },
    }),
    enabled_key: LEARNING_PROMOTE_ENABLED_KEY,
    enabled_by_default: true,
    schedule_text: "hourly at :30 from 20:30 to 03:30 UTC",
    failure_hint: "It runs `mike learning promote` (MIKE_BIN, else mike on PATH, else ~/.local/bin/mike). Exit code 3 means it left a file alone, because the file does not hold mike's marker or could not be copied or written; exit code 4 means it replaced a changed file and kept the old text; any other non-zero code is a failure. The files are under conflicts and replaced in ~/.local/state/mike-learning-promotion/latest.json.",
};

pub(super) const AUDIT: Job = Job {
    name: "learning_audit",
    label: "Weekly learning audit",
    description: "Reviews the previous week's sessions, lessons and tool use and publishes a report, so you can see whether the learning is helping.",
    script: "scripts/learning-audit",
    checkout_only: false,
    mike_command: Some(&["learning-audit"]),
    args: &["--weekly", "--sync"],
    timeout: Duration::from_secs(30 * 60),
    cadence: Cadence {
        weekday: Some(Weekday::Mon),
        hours: &[1, 2, 3, 4, 5, 6],
        minute: 0,
        period: Period::Week,
    },
    nice: 10,
    leased: true,
    alarm: None,
    enabled_key: LEARNING_AUDIT_ENABLED_KEY,
    enabled_by_default: true,
    schedule_text: "weekly, once on Monday between 01:00 and 06:59 UTC",
    failure_hint: "It runs `mike learning-audit` (MIKE_BIN, else mike on PATH, else ~/.local/bin/mike) against the capture database; run it by hand to see the error.",
};

#[cfg(test)]
pub(super) const SIX_HOURLY_FIXTURE: Job = Job {
    name: "six_hourly_fixture",
    label: "Six-hourly fixture",
    description: "A test job on the hour every six hours.",
    script: "scripts/six-hourly-fixture",
    checkout_only: true,
    mike_command: None,
    args: &[],
    timeout: Duration::from_secs(30 * 60),
    cadence: Cadence {
        weekday: None,
        hours: &[0, 6, 12, 18],
        minute: 0,
        period: Period::Hour,
    },
    nice: 19,
    leased: false,
    alarm: None,
    enabled_key: "six_hourly_fixture.enabled",
    enabled_by_default: true,
    schedule_text: "every six hours, at 00:00, 06:00, 12:00 and 18:00 UTC",
    failure_hint: "A fixture.",
};

pub(super) const LESSONS_COMMIT: Job = Job {
    name: "lessons_commit",
    label: "Lesson file commit",
    description: "Commits the lesson files the knowledge collector writes into .claude/lessons of this checkout, so the durable copy of the lessons is in git.",
    script: "scripts/lessons-commit",
    checkout_only: true,
    mike_command: None,
    args: &[],
    timeout: Duration::from_secs(10 * 60),
    cadence: Cadence {
        weekday: None,
        hours: &[1, 2, 3],
        minute: 30,
        period: Period::Day,
    },
    nice: 10,
    leased: false,
    alarm: None,
    enabled_key: LESSONS_COMMIT_ENABLED_KEY,
    enabled_by_default: true,
    schedule_text: "daily, once between 01:30 and 03:59 UTC (03:30 in Johannesburg)",
    failure_hint: "It commits only .claude/lessons on main, and stands aside while another git operation is in progress, so check that git status works in the checkout.",
};

pub(super) const USAGE_AUDIT: Job = Job {
    name: "usage_audit",
    label: "Weekly usage audit",
    description: "Reports where the week's Claude tokens went and raises an alarm when the cache re-write rate, context size, dead steering rules or evaluation metrics look wrong.",
    script: "scripts/usage-audit.sh",
    checkout_only: true,
    mike_command: None,
    args: &[],
    timeout: Duration::from_secs(30 * 60),
    cadence: Cadence {
        weekday: Some(Weekday::Sun),
        hours: &[6, 7, 8, 9, 10],
        minute: 0,
        period: Period::Week,
    },
    nice: 10,
    leased: true,
    alarm: Some(Alarm {
        exits: &[1],
        text: AlarmText::OutputTail,
    }),
    enabled_key: USAGE_AUDIT_ENABLED_KEY,
    enabled_by_default: true,
    schedule_text: "weekly, once on Sunday between 06:00 and 10:59 UTC (08:00 in Johannesburg)",
    failure_hint: "The audit reads the database with psql, so check that MIKE_DATABASE_URL in the checkout's .env answers. Exit code 1 is an alarm, not a failure.",
};

pub(super) const LESSON_RELATIONS: Job = Job {
    name: "lesson_relations",
    label: "Lesson relation detector",
    description: "Finds lessons that supersede, refine, repeat or contradict each other and has a second model adjudicate each claim, so the nightly consolidation can retire a lesson a newer one contradicts.",
    script: "scripts/lesson-relations",
    checkout_only: false,
    mike_command: Some(&["detect-lesson-relations"]),
    args: &[],
    timeout: Duration::from_secs(45 * 60),
    cadence: Cadence {
        weekday: None,
        hours: &[22, 23],
        minute: 0,
        period: Period::Day,
    },
    nice: 10,
    leased: true,
    alarm: None,
    enabled_key: LESSON_RELATIONS_ENABLED_KEY,
    enabled_by_default: true,
    schedule_text: "daily, once between 22:00 and 23:59 UTC, before the nightly lesson consolidation",
    failure_hint: "It runs `mike detect-lesson-relations` (MIKE_BIN, else mike on PATH, else ~/.local/bin/mike) and calls the proposer and adjudicator models, so check that both models answer and that lesson_relations.enabled is on.",
};

pub(super) const MEMORY_REVIEW: Job = Job {
    name: "memory_review",
    label: "Daily memory review",
    description: "A Claude Code session reads what memory returned to sessions since the last review, judges whether each return helped, and records the fix on the memory-keeper thread and the issue that covers it.",
    script: "scripts/memory-review",
    checkout_only: true,
    mike_command: None,
    args: &[],
    timeout: Duration::from_secs(45 * 60),
    cadence: Cadence {
        weekday: None,
        hours: &[5, 6, 7],
        minute: 15,
        period: Period::Day,
    },
    nice: 10,
    leased: true,
    alarm: None,
    enabled_key: MEMORY_REVIEW_ENABLED_KEY,
    enabled_by_default: true,
    schedule_text: "daily, once between 05:15 and 07:59 UTC, after the overnight supply verdicts",
    failure_hint: "It runs `claude -p` (CLAUDE_BIN, else claude on PATH, else ~/.local/bin/claude) through the proxy on localhost:9988, so check that claude is logged in on this machine and that the proxy answers.",
};

pub(super) const DECISIONS_LOOP: Job = Job {
    name: "decisions_loop",
    label: "Decisions loop",
    description: "Scores every decision point against its labels (AUROC, holds that were right, fail-open rate), and files a finding on the jev-decisions thread for a point below its bar.",
    script: "scripts/decisions-loop",
    checkout_only: false,
    mike_command: Some(&["decisions", "loop"]),
    args: &[],
    timeout: Duration::from_secs(10 * 60),
    cadence: Cadence {
        weekday: None,
        hours: &[
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
        ],
        minute: 40,
        period: Period::Hour,
    },
    nice: 19,
    leased: true,
    alarm: None,
    enabled_key: DECISIONS_LOOP_ENABLED_KEY,
    enabled_by_default: true,
    schedule_text: "every hour at :40, at any hour; it runs only when no run finished in the last 24 hours",
    failure_hint: "It runs `mike decisions loop` (MIKE_BIN, else mike on PATH, else ~/.local/bin/mike) against the capture database; run it by hand with --force to see the error.",
};

pub(super) const DECISION_MODEL: Job = Job {
    name: "decision_model",
    label: "Decision model training",
    description: "Trains mike's own decision model on what happened since its last training and puts it live, then scores it beside the one before on cases neither has seen.",
    script: "scripts/decision-model",
    checkout_only: false,
    mike_command: Some(&["decisions", "train"]),
    args: &[],
    timeout: Duration::from_secs(12 * 60 * 60),
    cadence: Cadence {
        weekday: None,
        hours: &[
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
        ],
        minute: 5,
        period: Period::Hour,
    },
    nice: 10,
    leased: false,
    alarm: None,
    enabled_key: DECISION_MODEL_ENABLED_KEY,
    enabled_by_default: true,
    schedule_text: "hourly at :05; a training starts from 20:05 to 03:05 UTC (22:05 to 05:05 in Johannesburg), only on the machine that serves the model and only when there are new outcomes; one that a deploy cut off goes on at any hour",
    failure_hint: "It works in ~/.local/share/mike/one-model: run.log says how far it came, run.err holds the error. Run `mike decisions train`, at any hour, and it goes on from the last save.",
};

pub(super) const KIT_REVIEWS: Job = Job {
    name: "kit_reviews",
    label: "Daily kit reviews",
    description: "Updates the ask-kit kits on this and the other machines, labels new lookups, and has a Claude Code session review three kits: any with a fix still unmerged, the one with the most signals, and those reviewed longest ago. A session merges its fix, and the kits are updated on every machine afterwards.",
    script: "scripts/kit-reviews",
    checkout_only: true,
    mike_command: None,
    args: &[],
    timeout: Duration::from_secs(2 * 60 * 60),
    cadence: Cadence {
        weekday: None,
        hours: &[2, 3, 4],
        minute: 15,
        period: Period::Day,
    },
    nice: 19,
    leased: false,
    alarm: None,
    enabled_key: KIT_REVIEWS_ENABLED_KEY,
    enabled_by_default: false,
    schedule_text: "daily, once between 02:15 and 04:59 UTC (04:15 to 06:59 in Johannesburg)",
    failure_hint: "It runs `ask-kit` (ASK_KIT_BIN, else ask-kit on PATH, else ~/.local/bin/ask-kit, version 0.8.0 or newer) and `claude -p` (CLAUDE_BIN, else claude on PATH, else ~/.local/bin/claude) through the proxy on localhost:9988. The last lines say which step failed: a kit or machine that could not be updated, labelling that could not reach its model, a kit whose review session failed, timed out or left a fix unmerged, or a machine that did not get what was merged.",
};

pub(crate) static JOBS: [Job; 9] = [
    PROMOTE,
    AUDIT,
    LESSONS_COMMIT,
    USAGE_AUDIT,
    LESSON_RELATIONS,
    MEMORY_REVIEW,
    DECISIONS_LOOP,
    DECISION_MODEL,
    KIT_REVIEWS,
];

#[cfg(test)]
pub(crate) fn leased_job_names() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = JOBS.iter().filter(|j| j.leased).map(|j| j.name).collect();
    names.sort_unstable();
    names
}
