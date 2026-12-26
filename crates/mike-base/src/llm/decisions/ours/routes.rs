use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::Duration;

use serde::Deserialize;

use crate::settings::meta_decisions::BUILT_IN_CORRECTIONS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Local,
    Claude,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    Waited,
    Soon,
    Background,
}

impl Lane {
    pub fn within(self, engine: Engine) -> Duration {
        Duration::from_secs(match (self, engine) {
            (Self::Waited, Engine::Local) => 3,
            (Self::Waited, Engine::Claude) => 10,
            (Self::Soon, _) => 20,
            (Self::Background, Engine::Local) => 30,
            (Self::Background, Engine::Claude) => 60,
        })
    }

    pub fn slot(self) -> u8 {
        match self {
            Self::Waited => 0,
            Self::Soon | Self::Background => 1,
        }
    }
}

const NOT_ASKED: &[&str] = &[
    "blocked_dialog",
    "fleet_commit_message",
    "session_judge",
    "thread_pick",
];

const FOR_A_PROMPT: &[&str] = &["lesson_supply", "recall_topic", "thread_pick"];

const WAITED: &[&str] = &[
    "code_finding_keep",
    "fleet_stop_check",
    "fleet_wake_check",
    "lesson_supply",
    "mail_reply_link",
    "needs_operator",
    "project_merge",
    "recall_topic",
];

const SOON: &[&str] = &[
    "correction_classifier",
    "leaf_judge",
    "problem_solver",
    "fleet_triage",
    "gate_blame",
];

pub fn engine(point: &str, local_points: &str) -> Option<Engine> {
    if NOT_ASKED.contains(&point) {
        None
    } else if names(local_points, point) {
        Some(Engine::Local)
    } else if FOR_A_PROMPT.contains(&point) {
        None
    } else {
        Some(Engine::Claude)
    }
}

pub fn lane(point: &str) -> Lane {
    if WAITED.contains(&point) {
        Lane::Waited
    } else if SOON.contains(&point) {
        Lane::Soon
    } else {
        Lane::Background
    }
}

pub const EVERY_POINT: &str = "all";

fn names(list: &str, point: &str) -> bool {
    list.split(',').map(str::trim).any(|named| named == point)
}

pub fn asks_jev(jev_points: &str, point: &str) -> bool {
    names(jev_points, EVERY_POINT) || names(jev_points, point)
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Correction {
    #[serde(default)]
    pub a: f64,
    pub b: f64,
    #[serde(default)]
    pub against: Option<String>,
    #[serde(default)]
    pub options: BTreeMap<String, f64>,
}

const LEAST: f64 = 1e-6;

impl Correction {
    pub fn yes(&self, probability: f64) -> f64 {
        let p = probability.clamp(LEAST, 1.0 - LEAST);
        let logit = self.b.mul_add((p / (1.0 - p)).ln(), self.a);
        1.0 / (1.0 + (-logit).exp())
    }

    fn choice(&self, mut shares: BTreeMap<String, f64>) -> BTreeMap<String, f64> {
        if let Some(against) = &self.against {
            let Some(before) = shares.get(against).copied() else {
                return shares;
            };
            let others = self.yes(1.0 - before);
            let scale = others / (1.0 - before).max(LEAST);
            for (option, share) in &mut shares {
                *share = if option == against {
                    1.0 - others
                } else {
                    *share * scale
                };
            }
        } else {
            for (option, share) in &mut shares {
                let own = self.options.get(option).copied().unwrap_or(0.0);
                *share = self.b.mul_add(share.max(LEAST).ln(), own).exp();
            }
        }
        let all: f64 = shares.values().sum();
        shares.values_mut().for_each(|share| *share /= all);
        shares
    }
}

type ByQuestion = BTreeMap<String, BTreeMap<String, Correction>>;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Corrections(ByQuestion);

static BUILT_IN: LazyLock<Corrections> =
    LazyLock::new(|| Corrections::read(include_str!("corrections.json")).unwrap_or_default());

impl Corrections {
    pub fn read(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text).map(Self)
    }

    pub fn of_setting(text: &str) -> Self {
        if text.trim() == BUILT_IN_CORRECTIONS {
            return BUILT_IN.clone();
        }
        Self::read(text).unwrap_or_else(|error| {
            tracing::error!(%error, "decisions: local_answers.corrections cannot be read; the built-in ones count");
            BUILT_IN.clone()
        })
    }

    fn get(&self, point: &str, question: &str) -> Option<&Correction> {
        let of_point = self.0.get(point)?;
        of_point.get(question).or_else(|| {
            of_point.iter().find_map(|(named, correction)| {
                named
                    .strip_suffix('*')
                    .is_some_and(|start| question.starts_with(start))
                    .then_some(correction)
            })
        })
    }

    pub fn yes(&self, point: &str, question: &str, probability: f64) -> f64 {
        self.get(point, question)
            .map_or(probability, |c| c.yes(probability))
    }

    pub fn choice(
        &self,
        point: &str,
        question: &str,
        shares: BTreeMap<String, f64>,
    ) -> BTreeMap<String, f64> {
        match self.get(point, question) {
            Some(correction) => correction.choice(shares),
            None => shares,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::meta_decisions::DEFAULT_LOCAL_POINTS;

    #[test]
    fn the_setting_names_all_points_some_or_none() {
        assert!(asks_jev("all", "turn_judge"));
        assert!(asks_jev("thread_pick, turn_judge", "turn_judge"));
        assert!(!asks_jev("thread_pick", "turn_judge"));
        assert!(!asks_jev("none", "turn_judge"));
        assert!(!asks_jev("", "turn_judge"));
    }

    #[test]
    fn every_point_named_here_is_a_registered_point() {
        let local: Vec<&str> = DEFAULT_LOCAL_POINTS.split(", ").collect();
        for point in [&local, FOR_A_PROMPT, NOT_ASKED, WAITED, SOON].concat() {
            assert!(
                crate::settings::meta_decisions::is_registered(point),
                "{point}"
            );
        }
    }

    fn line(a: f64, b: f64) -> Correction {
        Correction {
            a,
            b,
            against: None,
            options: BTreeMap::new(),
        }
    }

    fn shares(given: [(&str, f64); 3]) -> BTreeMap<String, f64> {
        given.map(|(option, p)| (option.to_owned(), p)).into()
    }

    fn likeliest(shares: &BTreeMap<String, f64>) -> Option<&str> {
        shares
            .iter()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(option, _)| option.as_str())
    }

    #[test]
    fn a_persons_prompt_never_waits_for_claude_and_the_setting_names_what_is_ours() {
        for point in FOR_A_PROMPT {
            assert_eq!(engine(point, "none"), None, "{point}");
        }
        assert_eq!(
            engine("lesson_supply", DEFAULT_LOCAL_POINTS),
            Some(Engine::Local)
        );
        assert_eq!(
            engine("turn_judge", DEFAULT_LOCAL_POINTS),
            Some(Engine::Claude)
        );
        assert_eq!(
            engine("turn_judge", "lesson_supply, turn_judge"),
            Some(Engine::Local)
        );
        assert_eq!(engine("fleet_commit_message", "fleet_commit_message"), None);
    }

    #[test]
    fn corrections_given_in_the_setting_replace_the_built_in_ones() -> serde_json::Result<()> {
        let given = Corrections::of_setting(r#"{"p": {"about_*": {"a": 3.0, "b": 1.0}}}"#);
        assert!(given.yes("p", "about_7", 0.5) > 0.9);
        assert!((given.yes("p", "else", 0.5) - 0.5).abs() < 1e-9);
        let built_in = Corrections::read(include_str!("corrections.json"))?;
        assert_eq!(Corrections::of_setting(BUILT_IN_CORRECTIONS), built_in);
        assert_eq!(Corrections::of_setting("{not json"), built_in);
        Ok(())
    }

    #[test]
    fn a_correction_moves_the_probability_and_keeps_it_between_none_and_one() {
        assert!((line(0.0, 1.0).yes(0.3) - 0.3).abs() < 1e-9);
        let up = line(2.0, 1.0);
        assert!(up.yes(0.3) > 0.7);
        for edge in [0.0, 1.0] {
            assert!((0.0..=1.0).contains(&up.yes(edge)));
        }
    }

    #[test]
    fn a_correction_of_a_choice_weighs_the_options_and_the_shares_still_add_up() {
        let given = shares([("unknown", 0.5), ("a", 0.4), ("b", 0.1)]);
        let against = Correction {
            against: Some("unknown".to_owned()),
            ..line(1.0, 1.0)
        };
        let moved = against.choice(given.clone());
        assert!(moved["unknown"] < 0.3 && likeliest(&moved) == Some("a"));
        assert!((moved["a"] / moved["b"] - 4.0).abs() < 1e-6);
        let weighed = Correction {
            options: BTreeMap::from([("b".to_owned(), 3.0)]),
            ..line(0.0, 1.0)
        }
        .choice(given);
        assert_eq!(likeliest(&weighed), Some("b"));
        for all in [moved, weighed] {
            assert!((all.values().sum::<f64>() - 1.0).abs() < 1e-9);
        }
    }

    #[test]
    fn corrections_file_reads_and_names_known_points_only() -> serde_json::Result<()> {
        let read = Corrections::read(include_str!("corrections.json"))?;
        for (point, questions) in &read.0 {
            assert!(
                crate::settings::meta_decisions::is_registered(point),
                "{point}"
            );
            assert!(
                questions.values().all(|c| c.a.is_finite() && c.b >= 0.0),
                "{point}"
            );
        }
        Ok(())
    }
}
