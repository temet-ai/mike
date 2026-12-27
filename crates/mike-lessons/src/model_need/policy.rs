use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

use super::{Basis, Observation, Outcome};
use crate::lesson_cache::snapshot::{LessonAudience, ModelOffer};
use crate::lesson_delivery::recipient;

fn zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Debug, Default, Clone, Serialize, PartialEq)]
pub(crate) struct Assessment {
    pub lesson_id: i64,
    pub project_id: i64,
    pub revision: i32,
    pub model: String,
    pub cohort: String,
    pub earlier: usize,
    #[serde(skip_serializing_if = "zero")]
    pub checked: usize,
    #[serde(skip_serializing_if = "zero")]
    pub checked_absent: usize,
    #[serde(skip_serializing_if = "zero")]
    pub checked_given: usize,
    #[serde(skip_serializing_if = "zero")]
    pub other_absent: usize,
    #[serde(skip_serializing_if = "zero")]
    pub other_given: usize,
    pub without: usize,
    pub with: usize,
    pub losses: usize,
    pub action: String,
}

fn decide(counts: &Assessment, sent: usize) -> (&'static str, Option<f64>) {
    if counts.losses != 0 {
        ("restore", None)
    } else if counts.other_absent >= 2 && counts.other_given >= 1 {
        ("match_role", Some(0.2))
    } else if (counts.without >= 5 && sent >= 2)
        || (counts.checked_absent >= 5 && counts.checked_given >= 2)
    {
        ("reduce", Some(0.2))
    } else if counts.without + counts.earlier >= 2
        || counts.checked + counts.checked_given + counts.checked_absent >= 3
        || counts.with >= 3
    {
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
    CheckedAbsent,
    Checked,
    CheckedGiven,
    OtherAbsent,
    OtherGiven,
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
        Basis::Checked => Task::Checked,
        Basis::CheckedGiven => Task::CheckedGiven,
        Basis::CheckedAbsent => Task::CheckedAbsent,
        Basis::OtherGiven => Task::OtherGiven,
        Basis::OtherAbsent => Task::OtherAbsent,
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
                Task::Checked => report.checked += 1,
                Task::CheckedGiven => report.checked_given += 1,
                Task::CheckedAbsent => report.checked_absent += 1,
                Task::OtherAbsent => report.other_absent += 1,
                Task::OtherGiven => report.other_given += 1,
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
    let mut losses = std::collections::BTreeSet::new();
    let mut blocked = std::collections::BTreeSet::new();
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
        if row.outcome != Outcome::Did {
            let mut base = key.clone();
            if let Some((cohort, _)) = base.4.split_once("/role/") {
                base.4 = cohort.to_owned();
                blocked.insert(base);
            } else {
                losses.insert(base);
            }
        }
        groups
            .entry(key)
            .or_insert_with(|| Group::new(&row, model))
            .add(&row);
    }
    groups
        .into_values()
        .filter(|g| g.consistent)
        .map(|mut g| {
            let r = &g.report;
            let role = r.cohort.split_once("/role/");
            let base = role.map_or(r.cohort.as_str(), |s| s.0);
            let key = (
                r.project_id,
                r.lesson_id,
                r.revision,
                r.model.clone(),
                base.to_owned(),
            );
            let stop = if role.is_some() {
                losses.contains(&key)
            } else {
                blocked.contains(&key)
            };
            if stop && !g.tasks.values().any(|task| *task == Task::Loss) {
                g.report.losses += 1;
            }
            g.finish()
        })
        .collect()
}
