use std::collections::BTreeMap;

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::findings::Finding;
use super::report::Report;
use super::rows::{int, rows, text};
use crate::model_need::{self, Assessment};

const EVIDENCE_DAYS: i64 = 30;
const SHOWN: usize = 20;
const KEEP: &str = "keep";
const ACTIONS: [&str; 5] = ["reduce", "match_role", "restore", "compare", KEEP];

#[derive(Debug, Default, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum GuidanceByModel {
    #[default]
    NotRead,
    Read {
        from: String,
        until: String,
        assessments: Vec<Assessment>,
    },
    Unavailable {
        from: String,
        until: String,
        error: String,
    },
}

pub(super) async fn add(pool: &PgPool, until: DateTime<Utc>, report: &mut Report) {
    record(model_need::audit(pool, until).await, until, report);
}

fn record(read: Result<Vec<Assessment>, sqlx::Error>, until: DateTime<Utc>, report: &mut Report) {
    let from = (until - TimeDelta::days(EVIDENCE_DAYS)).to_rfc3339();
    let until = until.to_rfc3339();
    report.model_guidance = match read {
        Ok(assessments) => GuidanceByModel::Read {
            from,
            until,
            assessments,
        },
        Err(error) => {
            let error = error.to_string();
            tracing::warn!(%error, "learning audit could not read guidance by model version");
            report.findings.push(Finding::new(
                "model_guidance_failed",
                "global",
                Some(json!({ "error": error })),
            ));
            GuidanceByModel::Unavailable { from, until, error }
        }
    };
}

pub(super) fn render(report: &Report) -> Vec<String> {
    let mut lines = vec![
        String::new(),
        "## Lessons offered less by model version".to_owned(),
        String::new(),
    ];
    match &report.model_guidance {
        GuidanceByModel::NotRead => return Vec::new(),
        GuidanceByModel::Unavailable { error, .. } => {
            lines.push(format!("Not available: {error}."));
        }
        GuidanceByModel::Read {
            from,
            until,
            assessments,
        } => {
            lines.extend(scope(from, until));
            if assessments.is_empty() {
                lines.push(
                    "- No eligible lessons had enough evidence to assess in this period."
                        .to_owned(),
                );
            } else {
                lines.extend(by_model(assessments));
                lines.extend(by_lesson(assessments, &report.data));
            }
        }
    }
    lines
}

fn scope(from: &str, until: &str) -> [String; 4] {
    [
        concat!(
            "Mike counts each lesson separately by model version and type of work. ",
            "A known miss or correction restores ordinary delivery. ",
            "Requests with an unknown model get their usual lessons."
        )
        .to_owned(),
        String::new(),
        format!(
            concat!(
                "These counts cover independent tasks over {} days, from {} to {}. ",
                "The rates describe the current policy. Actual deliveries are recorded separately. ",
                "Task differences limit what these counts tell us about cause and effect."
            ),
            EVIDENCE_DAYS, from, until
        ),
        String::new(),
    ]
}

fn rank(action: &str) -> usize {
    ACTIONS
        .iter()
        .position(|known| *known == action)
        .unwrap_or(ACTIONS.len())
}

fn by_model(assessments: &[Assessment]) -> Vec<String> {
    let mut models: BTreeMap<&str, [usize; ACTIONS.len()]> = BTreeMap::new();
    for assessment in assessments {
        let counts = models.entry(&assessment.model).or_default();
        if let Some(count) = counts.get_mut(rank(&assessment.action)) {
            *count += 1;
        }
    }
    let mut lines = vec![
        "| Model | Reduced after comparison | Reduced for this role | Restored | Comparing | Too few tasks |".to_owned(),
        "|---|---:|---:|---:|---:|---:|".to_owned(),
    ];
    lines.extend(
        models
            .iter()
            .map(|(model, [reduce, role, restore, compare, keep])| {
                format!("| {model} | {reduce} | {role} | {restore} | {compare} | {keep} |")
            }),
    );
    lines
}

fn project_names(data: &Value) -> BTreeMap<i64, String> {
    rows(data, "project_names")
        .iter()
        .map(|row| (int(row, "project_id"), text(row, "project_path")))
        .collect()
}

fn doing(action: &str) -> &str {
    match action {
        "reduce" => "offers it about 1 time in 5",
        "match_role" => "offers it about 1 time in 5 for this role",
        "restore" => "as usual after a loss",
        "compare" => "withholds it about 1 time in 10",
        KEEP => "as usual",
        other => other,
    }
}

fn project(names: &BTreeMap<i64, String>, id: i64) -> String {
    names
        .get(&id)
        .cloned()
        .unwrap_or_else(|| format!("project {id}"))
}

fn task_results(a: &Assessment) -> bool {
    a.checked > 0 || a.checked_absent > 0 || a.checked_given > 0
}

fn by_lesson(assessments: &[Assessment], data: &Value) -> Vec<String> {
    let mut listed: Vec<&Assessment> = assessments
        .iter()
        .filter(|a| a.action != KEEP || task_results(a) || a.other_absent > 0 || a.other_given > 0)
        .collect();
    listed.sort_by_key(|a| {
        (
            rank(&a.action),
            a.project_id,
            a.lesson_id,
            &a.model,
            &a.cohort,
        )
    });
    let names = project_names(data);
    let mut methods = Vec::new();
    let mut checks = Vec::new();
    let mut roles = Vec::new();
    for a in listed.iter().take(SHOWN) {
        let project = project(&names, a.project_id);
        if let Some((cohort, role)) = a.cohort.rsplit_once("/role/") {
            roles.push(format!(
                "| {project} | {} | {} | {} ({cohort}) | {role} | {} | {} | {} | {} |",
                a.lesson_id,
                a.revision,
                a.model,
                a.other_absent,
                a.other_given,
                a.losses,
                doing(&a.action),
            ));
            continue;
        }
        let lesson = format!(
            "| {project} | {} | {} | {} ({})",
            a.lesson_id, a.revision, a.model, a.cohort
        );
        let policy = doing(&a.action);
        if task_results(a) {
            checks.push(format!(
                "{lesson} | {} | {} | {} | {} | {policy} |",
                a.checked, a.checked_absent, a.checked_given, a.losses,
            ));
        }
        if !task_results(a) || a.earlier > 0 || a.without > 0 || a.with > 0 {
            methods.push(format!(
                "{lesson} | {} | {} | {} | {} | {policy} |",
                a.earlier, a.without, a.with, a.losses,
            ));
        }
    }
    let mut lines = Vec::new();
    if !methods.is_empty() {
        lines.extend([
            String::new(),
            "The first three counts show verified actions. Mike checks the outcome of tasks separately.".to_owned(),
            String::new(),
            "| Project | Lesson | Revision | Model | Before the hint | Held back | Given | Missed or corrected | What mike does now |".to_owned(),
            "|---|---:|---:|---|---:|---:|---:|---:|---|".to_owned(),
        ]);
        lines.extend(methods);
    }
    if !checks.is_empty() {
        lines.extend([
            String::new(),
            "The tasks passed their checks. Whether the model used the advice is unknown. Three successes with ordinary delivery can start a trial. Reducing delivery requires five successes without the hint and two with it in that trial.".to_owned(),
            String::new(),
            "| Project | Lesson | Revision | Model | Ordinary delivery | Trial without hint | Trial with hint | Missed or corrected | What mike does now |".to_owned(),
            "|---|---:|---:|---|---:|---:|---:|---:|---|".to_owned(),
        ]);
        lines.extend(checks);
    }
    if !roles.is_empty() {
        lines.extend([
            String::new(),
            "These hints concern another role. Mike reduces delivery only for the assigned role after two successful issues without the hint and one with it. The other role’s work remains untested.".to_owned(),
            String::new(),
            "| Project | Lesson | Revision | Model | Assigned role | Without hint | With hint | Missed or corrected | What mike does now |".to_owned(),
            "|---|---:|---:|---|---|---:|---:|---:|---|".to_owned(),
        ]);
        lines.extend(roles);
    }
    if listed.len() > SHOWN {
        lines.extend([
            String::new(),
            format!(
                "- {} more are in the JSON report under model_guidance.",
                listed.len() - SHOWN
            ),
        ]);
    }
    lines
}

#[cfg(test)]
#[path = "model_guidance_tests.rs"]
mod tests;
