use std::collections::BTreeSet;

use serde_json::Value;

use super::model::{Kind, Told};

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Offered {
    #[default]
    NotKnown,
    YesNo,
    Options(BTreeSet<String>),
    Levels,
}

impl Offered {
    pub fn read(offered: Option<&Value>) -> Self {
        let Some(offered) = offered else {
            return Self::NotKnown;
        };
        match offered.get("type").and_then(Value::as_str) {
            Some("yes_no") => Self::YesNo,
            Some("score") => Self::Levels,
            Some("choice") => offered
                .get("options")
                .and_then(Value::as_array)
                .and_then(|options| {
                    options
                        .iter()
                        .map(|option| option.as_str().map(str::to_owned))
                        .collect::<Option<BTreeSet<String>>>()
                })
                .map_or(Self::NotKnown, Self::Options),
            _ => Self::NotKnown,
        }
    }

    pub fn lets_live_answer(&self, kind: Kind, told: &Told) -> bool {
        let mut answers = told.chances.keys();
        match (self, kind) {
            (Self::YesNo | Self::NotKnown, Kind::YesNo) => true,
            (Self::Options(options), Kind::Ranked) => options.iter().eq(answers),
            (Self::Options(options), Kind::Fixed) => answers.all(|one| options.contains(one)),
            (Self::Levels, Kind::Fixed) => answers.all(|one| one.parse::<f64>().is_ok()),
            _ => false,
        }
    }

    pub fn shown(&self) -> Value {
        match self {
            Self::NotKnown => Value::Null,
            Self::YesNo => "yes_no".into(),
            Self::Levels => "score".into(),
            Self::Options(options) => options.iter().cloned().collect(),
        }
    }
}
