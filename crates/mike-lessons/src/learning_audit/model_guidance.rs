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
const ACTIONS: [&str; 4] = ["reduce", "restore", "compare", KEEP];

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
            "Mike offers a lesson less often to a model version that has done what the lesson asks without it, ",
            "and offers it as usual again after a known miss or correction. ",
            "A request whose model is not known gets its lessons as usual."
        )
        .to_owned(),
        String::new(),
        format!(
            concat!(
                "These counts cover independent tasks over {} days, from {} to {}. ",
                "The last column shows the current policy. Actual deliveries are recorded separately. ",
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
        "| Model | Lessons offered 1 time in 5 | As usual after a loss | Withheld 1 time in 10 | As usual, too few tasks |".to_owned(),
        "|---|---:|---:|---:|---:|".to_owned(),
    ];
    lines.extend(
        models
            .iter()
            .map(|(model, [reduce, restore, compare, keep])| {
                format!("| {model} | {reduce} | {restore} | {compare} | {keep} |")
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
        "reduce" => "offers it 1 time in 5",
        "restore" => "as usual after a loss",
        "compare" => "withholds it 1 time in 10",
        other => other,
    }
}

fn by_lesson(assessments: &[Assessment], data: &Value) -> Vec<String> {
    let mut listed: Vec<&Assessment> = assessments
        .iter()
        .filter(|assessment| assessment.action != KEEP)
        .collect();
    if listed.is_empty() {
        return Vec::new();
    }
    listed.sort_by_key(|assessment| {
        (
            rank(&assessment.action),
            assessment.project_id,
            assessment.lesson_id,
            &assessment.model,
        )
    });
    let names = project_names(data);
    let mut lines = vec![
        String::new(),
        "| Project | Lesson | Revision | Model | Verified before a hint | Verified when held back | Verified when given | Missed or corrected | What mike does now |".to_owned(),
        "|---|---:|---:|---|---:|---:|---:|---:|---|".to_owned(),
    ];
    lines.extend(listed.iter().take(SHOWN).map(|assessment| {
        let project = names
            .get(&assessment.project_id)
            .cloned()
            .unwrap_or_else(|| format!("project {}", assessment.project_id));
        format!(
            "| {project} | {} | {} | {} | {} | {} | {} | {} | {} |",
            assessment.lesson_id,
            assessment.revision,
            format_args!("{} ({})", assessment.model, assessment.cohort),
            assessment.earlier,
            assessment.without,
            assessment.with,
            assessment.losses,
            doing(&assessment.action),
        )
    }));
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
