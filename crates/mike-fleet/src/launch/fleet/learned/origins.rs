use chrono::Duration;

use super::{
    caveats, docs_pass, effort, exceptions, gate_blame, leaf_checks, needs_operator, remedy,
    rewritten, solver, stop, stop_reported, triage, triage_persisted, triage_retry, wake, woken,
};
use crate::change_record::code_scan::judge as code_finding;
use crate::launch::fleet::decisions::{
    commit_message, effort as effort_point, stop as stop_point, triage as triage_point,
    wake as wake_point,
};
use crate::launch::fleet::leaves::{judge_jev, solver_jev};
use crate::launch::fleet::{gate_blame_jev, operator_route};

const DAYS_KNOWN: i64 = 120;
const DAYS_GIT_KEEPS_REPLACED_COMMITS: i64 = 14;
const DAYS_OF_DOCUMENTS: i64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Origin {
    pub point: &'static str,
    pub variant: &'static str,
    pub source: &'static str,
    pub writer: &'static str,
    pub teaches: bool,
    pub version: i32,
    days: i64,
}

impl Origin {
    const fn that_teaches(self) -> Self {
        Self {
            teaches: true,
            ..self
        }
    }

    const fn version(self, version: i32) -> Self {
        Self { version, ..self }
    }

    const fn looks_back(self, days: i64) -> Self {
        Self { days, ..self }
    }

    pub fn look_back(&self) -> Duration {
        Duration::days(self.days)
    }
}

const fn origin(
    (point, variant): (&'static str, &'static str),
    source: &'static str,
    writer: &'static str,
) -> Origin {
    Origin {
        point,
        variant,
        source,
        writer,
        teaches: false,
        version: 1,
        days: DAYS_KNOWN,
    }
}

const TRIAGE: (&str, &str) = ("fleet_triage", triage_point::QUESTION_SET);
const STOP: (&str, &str) = ("fleet_stop_check", stop_point::QUESTION_SET);
const WAKE: (&str, &str) = ("fleet_wake_check", wake_point::QUESTION_SET);
const EFFORT: (&str, &str) = ("fleet_effort", effort_point::QUESTION_SET);
const MESSAGE: (&str, &str) = ("fleet_commit_message", commit_message::QUESTION_SET);
const OPERATOR: (&str, &str) = (operator_route::POINT, operator_route::QUESTION_SET);
const LEAF: (&str, &str) = (judge_jev::POINT, judge_jev::QUESTION_SET);
const BLAME: (&str, &str) = (gate_blame_jev::POINT, gate_blame_jev::QUESTION_SET);
const SOLVER: (&str, &str) = (solver_jev::POINT, solver_jev::QUESTION_SET);
const FINDING: (&str, &str) = (code_finding::POINT, code_finding::QUESTION_SET);
const DOCS: (&str, &str) = (docs_pass::POINT, docs_pass::QUESTION_SET);

pub const ORIGINS: [Origin; 25] = [
    origin(TRIAGE, triage::SOURCE, "code")
        .that_teaches()
        .version(2),
    origin(TRIAGE, triage_retry::SOURCE, "code").that_teaches(),
    origin(TRIAGE, triage_persisted::SOURCE, "code").that_teaches(),
    origin(STOP, stop::SOURCE, "session").that_teaches(),
    origin(STOP, stop::OWN_WORK, "code"),
    origin(STOP, stop_reported::SOURCE, "session").that_teaches(),
    origin(WAKE, wake::SOURCE, "session"),
    origin(WAKE, woken::SOURCE, "git").that_teaches(),
    origin(OPERATOR, needs_operator::BY_NAME, "session").that_teaches(),
    origin(OPERATOR, needs_operator::BY_COORDINATOR, "session"),
    origin(OPERATOR, needs_operator::BY_OPERATOR, "operator"),
    origin(OPERATOR, needs_operator::IN_HIS_WORDS, "operator").that_teaches(),
    origin(EFFORT, effort::SOURCE, "code").that_teaches(),
    origin(LEAF, leaf_checks::SOURCE, "code")
        .that_teaches()
        .version(2),
    origin(LEAF, leaf_checks::BEFORE, "code").that_teaches(),
    origin(LEAF, caveats::SOURCE, "session").that_teaches(),
    origin(BLAME, gate_blame::SOURCE, "code")
        .that_teaches()
        .version(2),
    origin(SOLVER, solver::SOURCE, "session"),
    origin(SOLVER, remedy::SOURCE, "code").that_teaches(),
    origin(MESSAGE, rewritten::REWORDED, "git")
        .that_teaches()
        .looks_back(DAYS_GIT_KEEPS_REPLACED_COMMITS),
    origin(MESSAGE, rewritten::SPLIT, "git")
        .that_teaches()
        .looks_back(DAYS_GIT_KEEPS_REPLACED_COMMITS),
    origin(FINDING, exceptions::ACCEPTED, "operator").that_teaches(),
    origin(FINDING, exceptions::REVERSED, "code").that_teaches(),
    origin(DOCS, docs_pass::FOLLOWED, "git")
        .that_teaches()
        .looks_back(DAYS_OF_DOCUMENTS),
    origin(DOCS, docs_pass::UNCHANGED, "git")
        .that_teaches()
        .looks_back(DAYS_OF_DOCUMENTS),
];
