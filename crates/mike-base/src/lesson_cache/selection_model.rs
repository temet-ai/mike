use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const FEATURE_VERSION: i32 = 1;
pub const WARM_FROM: i64 = 6;
pub const INPUTS: usize = 16;
pub const FEATURES: [&str; INPUTS] = [
    "one",
    "prompt_match",
    "recent_match",
    "no_vectors",
    "situation",
    "no_situation",
    "names_match",
    "words_match",
    "used_shift",
    "applicable_shift",
    "program",
    "situational",
    "correction",
    "preference",
    "warning",
    "length",
];

const PRIOR_SESSIONS: f64 = 4.0;
const USUAL_CHARS: f64 = 300.0;
const EDGE: f64 = 0.01;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UseRecord {
    pub judged: i64,
    pub applicable: i64,
    pub told: i64,
    pub used: i64,
}

impl UseRecord {
    pub fn is_warm(self) -> bool {
        self.judged >= WARM_FROM
    }

    pub(super) fn match_weight(self) -> f64 {
        let share = |hits: i64, of: i64| (hits as f64 + 1.0) / (of as f64 + 2.0);
        let was_ignored = self.told > self.used;
        let followed = if was_ignored {
            share(self.used, self.told)
        } else {
            1.0
        };
        2.0 * share(self.applicable, self.judged) * followed
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonKind {
    Correction,
    Preference,
    Warning,
    #[default]
    Other,
}

impl LessonKind {
    pub fn of(code: &str) -> Self {
        match code {
            "correction" => Self::Correction,
            "preference" => Self::Preference,
            "warning" => Self::Warning,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct SelectionInputs {
    pub prompt_match: Option<f64>,
    pub recent_match: Option<f64>,
    pub situation: Option<f64>,
    pub names_match: f64,
    pub words_match: f64,
    pub record: UseRecord,
    pub kind: LessonKind,
    pub situational: bool,
    pub program: bool,
    pub chars: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rates {
    pub applicable: f64,
    pub used: f64,
}

impl Rates {
    pub const EVEN: Self = Self {
        applicable: 0.5,
        used: 0.5,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Priors {
    pub person: Rates,
    pub program: Rates,
}

impl Priors {
    pub const EVEN: Self = Self {
        person: Rates::EVEN,
        program: Rates::EVEN,
    };

    fn of(&self, program: bool) -> Rates {
        if program { self.program } else { self.person }
    }
}

fn shift(hits: i64, of: i64, prior: f64) -> f64 {
    let prior = prior.clamp(EDGE, 1.0 - EDGE);
    let (hits, of) = (hits.max(0) as f64, of.max(0) as f64);
    let smoothed = (hits + PRIOR_SESSIONS * prior) / (of + PRIOR_SESSIONS);
    log_odds(smoothed) - log_odds(prior)
}

fn log_odds(share: f64) -> f64 {
    (share / (1.0 - share)).ln()
}

impl SelectionInputs {
    pub fn flat(&self) -> Value {
        let yes = |is: bool| u8::from(is);
        json!({
            "prompt_match": self.prompt_match.unwrap_or(0.0),
            "no_prompt_match": yes(self.prompt_match.is_none()),
            "recent_match": self.recent_match.unwrap_or(0.0),
            "no_recent_match": yes(self.recent_match.is_none()),
            "situation": self.situation.unwrap_or(0.0),
            "no_situation": yes(self.situation.is_none()),
            "names_match": self.names_match,
            "words_match": self.words_match,
            "judged": self.record.judged,
            "applicable": self.record.applicable,
            "told": self.record.told,
            "used": self.record.used,
            "correction": yes(self.kind == LessonKind::Correction),
            "preference": yes(self.kind == LessonKind::Preference),
            "warning": yes(self.kind == LessonKind::Warning),
            "situational": yes(self.situational),
            "program": yes(self.program),
            "chars": self.chars,
        })
    }

    pub fn from_flat(flat: &Value) -> Option<Self> {
        let number = |name: &str| flat.get(name)?.as_f64();
        let yes = |name: &str| number(name).map(|value| value > 0.5);
        let known = |name: &str, missing: &str| {
            let value = number(name)?;
            Some((!yes(missing)?).then_some(value))
        };
        let count = |name: &str| number(name).map(|value| value as i64);
        let kind = match (yes("correction")?, yes("preference")?, yes("warning")?) {
            (true, _, _) => LessonKind::Correction,
            (_, true, _) => LessonKind::Preference,
            (_, _, true) => LessonKind::Warning,
            _ => LessonKind::Other,
        };
        Some(Self {
            prompt_match: known("prompt_match", "no_prompt_match")?,
            recent_match: known("recent_match", "no_recent_match")?,
            situation: known("situation", "no_situation")?,
            names_match: number("names_match")?,
            words_match: number("words_match")?,
            record: UseRecord {
                judged: count("judged")?,
                applicable: count("applicable")?,
                told: count("told")?,
                used: count("used")?,
            },
            kind,
            situational: yes("situational")?,
            program: yes("program")?,
            chars: number("chars")? as u32,
        })
    }

    pub fn values(&self, priors: &Priors) -> [f64; INPUTS] {
        let prior = priors.of(self.program);
        let yes = |is: bool| f64::from(u8::from(is));
        [
            1.0,
            self.prompt_match.unwrap_or(0.0),
            self.recent_match.unwrap_or(0.0),
            yes(self.recent_match.is_none()),
            self.situation.unwrap_or(0.0),
            yes(self.situation.is_none()),
            self.names_match,
            self.words_match,
            shift(self.record.used, self.record.told, prior.used),
            shift(self.record.applicable, self.record.judged, prior.applicable),
            yes(self.program),
            yes(self.situational),
            yes(self.kind == LessonKind::Correction),
            yes(self.kind == LessonKind::Preference),
            yes(self.kind == LessonKind::Warning),
            (f64::from(self.chars.max(1)) / USUAL_CHARS).ln(),
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectionCall {
    Keep,
    Hold,
    Ask,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct KeepBar {
    #[serde(default)]
    pub helped: f64,
    pub applied: f64,
    pub beside_text: f64,
    pub reader_sends_applied: f64,
    pub reader_sends_beside: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Keep {
    pub from: f64,
    pub bar: KeepBar,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Cut {
    pub hold_below: Option<f64>,
    pub keep: Option<Keep>,
}

impl Cut {
    pub fn call(&self, applicable: f64) -> SelectionCall {
        if self.hold_below.is_some_and(|below| applicable < below) {
            SelectionCall::Hold
        } else if self.keep.is_some_and(|keep| applicable >= keep.from) {
            SelectionCall::Keep
        } else {
            SelectionCall::Ask
        }
    }

    pub fn decides(&self) -> bool {
        self.hold_below.is_some() || self.keep.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Cuts {
    pub warm: Cut,
    pub cold: Cut,
}

impl Cuts {
    pub fn of(&self, record: UseRecord) -> &Cut {
        if record.is_warm() {
            &self.warm
        } else {
            &self.cold
        }
    }

    pub fn decides(&self) -> bool {
        self.warm.decides() || self.cold.decides()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelKind {
    #[default]
    AllInputs,
    ShareOfEachLesson,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SelectionModel {
    #[serde(default)]
    pub kind: ModelKind,
    pub features: Vec<String>,
    pub applicable: Vec<f64>,
    pub used: Option<Vec<f64>>,
    pub priors: Priors,
    pub cuts: Cuts,
}

fn probability(weights: &[f64], values: &[f64]) -> f64 {
    let sum: f64 = weights
        .iter()
        .zip(values)
        .map(|(weight, value)| weight * value)
        .sum();
    1.0 / (1.0 + (-sum).exp())
}

impl SelectionModel {
    pub fn new(applicable: Vec<f64>, used: Option<Vec<f64>>, priors: Priors, cuts: Cuts) -> Self {
        Self {
            kind: ModelKind::AllInputs,
            features: FEATURES.iter().map(|name| (*name).to_owned()).collect(),
            applicable,
            used,
            priors,
            cuts,
        }
    }

    pub fn share_of_each_lesson(used: Option<Vec<f64>>, priors: Priors) -> Self {
        let usual = |rates: Rates| log_odds(rates.applicable.clamp(EDGE, 1.0 - EDGE));
        let applicable = FEATURES
            .iter()
            .map(|name| match *name {
                "one" => usual(priors.person),
                "applicable_shift" => 1.0,
                "program" => usual(priors.program) - usual(priors.person),
                _ => 0.0,
            })
            .collect();
        Self {
            kind: ModelKind::ShareOfEachLesson,
            ..Self::new(applicable, used, priors, Cuts::default())
        }
    }

    pub fn decides_about(&self, inputs: &SelectionInputs) -> bool {
        self.kind == ModelKind::AllInputs || inputs.record.judged > 0
    }

    pub fn reads_these_features(&self) -> bool {
        self.features == FEATURES
            && std::iter::once(&self.applicable)
                .chain(&self.used)
                .all(|head| head.len() == INPUTS && head.iter().all(|weight| weight.is_finite()))
    }

    pub fn chances(&self, inputs: &SelectionInputs) -> Chances {
        let values = inputs.values(&self.priors);
        let applicable = probability(&self.applicable, &values);
        Chances {
            applicable,
            useful: self
                .used
                .as_ref()
                .map(|used| applicable * probability(used, &values)),
        }
    }

    pub fn judge(&self, inputs: &SelectionInputs) -> (Chances, SelectionCall) {
        let chances = self.chances(inputs);
        let call = if self.decides_about(inputs) {
            self.cuts.of(inputs.record).call(chances.worth())
        } else {
            SelectionCall::Ask
        };
        (chances, call)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Chances {
    pub applicable: f64,
    pub useful: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveSelection {
    pub fit_id: i64,
    pub learnt_until: DateTime<Utc>,
    pub model: SelectionModel,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SelectionEstimate {
    pub useful: Option<f64>,
    pub applicable: f64,
    pub call: SelectionCall,
    pub fit: i64,
}

impl Chances {
    pub fn worth(&self) -> f64 {
        self.useful.unwrap_or(self.applicable)
    }
}

impl ActiveSelection {
    pub fn estimate(&self, inputs: &SelectionInputs) -> SelectionEstimate {
        let (chances, call) = self.model.judge(inputs);
        SelectionEstimate {
            useful: chances.useful,
            applicable: chances.applicable,
            call,
            fit: self.fit_id,
        }
    }
}

#[cfg(test)]
#[path = "selection_model_tests.rs"]
mod tests;
