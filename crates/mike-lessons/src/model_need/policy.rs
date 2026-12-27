use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

use super::{Basis, Observation, Outcome};
use crate::lesson_cache::snapshot::{LessonAudience, ModelOffer};
use crate::lesson_delivery::recipient;

#[derive(Debug, Default, Clone, Serialize, PartialEq)]
pub(crate) struct Assessment {
    pub lesson_id: i64,
    pub project_id: i64,
    pub revision: i32,
    pub model: String,
    pub cohort: String,
    pub earlier: usize,
    pub without: usize,
    pub with: usize,
    pub losses: usize,
    pub action: String,
}

fn decide(counts: &Assessment, sent: usize) -> (&'static str, Option<f64>) {
    if counts.losses != 0 {
        ("restore", None)
    } else if counts.without >= 5 && sent >= 2 {
        ("reduce", Some(0.2))
    } else if counts.without + counts.earlier >= 2 || counts.with >= 3 {
        ("compare", Some(0.9))
    } else {
        ("keep", None)
    }
}

fn optional(row: &Observation) -> bool {
    if !matches!(row.source.as_str(), "judge" | "harvester")
        || !matches!(row.kind.as_str(), "correction" | "convention")
        || row.audience_role.is_some()
        || !matches!(row.audience.as_deref(), Some("any" | "operator"))
    {
        return false;
    }
    let text = row.text.to_lowercase();
    let protected = [
        "permission",
        "approv",
        "authori",
        "consent",
        "secur",
        "secret",
        "password",
        "credential",
        "privacy",
        "private",
        "safety",
        "access token",
        "destruct",
        "delete",
        "wipe",
        "force",
        "deploy",
        "publish",
        "production",
        "operator",
        "the user",
        "must",
        "required",
        "always",
        "never",
        "do not",
        "don't",
        "only if",
        "unless",
        "forbid",
        "prohibit",
        "before ending",
        "ask first",
        "without asking",
    ];
    !protected.iter().any(|word| text.contains(word))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Task {
    Earlier,
    Withheld,
    Supplied,
    Sent,
    Loss,
}

fn task(row: &Observation) -> Task {
    if row.outcome != Outcome::Did {
        return Task::Loss;
    }
    match row.basis {
        Basis::Earlier => Task::Earlier,
        Basis::Supplied => Task::Supplied,
        Basis::Withheld => Task::Withheld,
        Basis::Sent => Task::Sent,
    }
}

struct Group {
    report: Assessment,
    offer: ModelOffer,
    tasks: BTreeMap<String, Task>,
    consistent: bool,
}

impl Group {
    fn new(row: &Observation, model: String) -> Self {
        let report = Assessment {
            lesson_id: row.lesson_id,
            project_id: row.project_id,
            revision: row.revision,
            model,
            cohort: row.cohort.clone(),
            ..Assessment::default()
        };
        Self {
            report,
            offer: ModelOffer {
                project_id: row.project_id,
                revision: row.revision,
                text: row.text.clone(),
                kind: row.kind.clone(),
                audience: LessonAudience::of_stored(
                    row.audience.as_deref(),
                    row.audience_role.clone(),
                ),
                chance: 1.0,
            },
            tasks: BTreeMap::new(),
            consistent: true,
        }
    }

    fn add(&mut self, row: &Observation) {
        self.consistent &= row.text == self.offer.text
            && row.kind == self.offer.kind
            && self.offer.audience
                == LessonAudience::of_stored(row.audience.as_deref(), row.audience_role.clone());
        let result = task(row);
        let previous = self.tasks.entry(row.family.clone()).or_insert(result);
        *previous = (*previous).max(result);
    }

    fn finish(mut self) -> (Assessment, Option<ModelOffer>) {
        let mut sent = 0;
        let report = &mut self.report;
        for task in self.tasks.values() {
            match task {
                Task::Loss => report.losses += 1,
                Task::Earlier => report.earlier += 1,
                Task::Withheld => report.without += 1,
                Task::Sent => {
                    report.with += 1;
                    sent += 1;
                }
                Task::Supplied => report.with += 1,
            }
        }
        let (action, chance) = decide(report, sent);
        report.action = action.to_owned();
        let offer = chance.map(|chance| ModelOffer {
            chance,
            ..self.offer
        });
        (self.report, offer)
    }
}

pub(super) fn assess(
    rows: Vec<Observation>,
    until: DateTime<Utc>,
) -> Vec<(Assessment, Option<ModelOffer>)> {
    let mut groups = BTreeMap::new();
    for row in rows {
        if row.at >= until
            || row.at < until - Duration::days(30)
            || row.family.is_empty()
            || !optional(&row)
        {
            continue;
        }
        let Some(model) = recipient::exact(&row.model) else {
            continue;
        };
        let key = (
            row.project_id,
            row.lesson_id,
            row.revision,
            model.clone(),
            row.cohort.clone(),
        );
        groups
            .entry(key)
            .or_insert_with(|| Group::new(&row, model))
            .add(&row);
    }
    groups
        .into_values()
        .filter(|g| g.consistent)
        .map(Group::finish)
        .collect()
}
