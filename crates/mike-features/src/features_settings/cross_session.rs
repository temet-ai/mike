use serde::Serialize;

pub const THRESHOLD_MODE_KEY: &str = "guard.threshold.mode";
pub const THRESHOLD_MIN_LABELLED_KEY: &str = "guard.threshold.min_labelled";
pub const HYSTERESIS_KEY: &str = "guard.threshold.hysteresis";
pub const COOLDOWN_DAYS_KEY: &str = "guard.threshold.cooldown_days";
pub const CEILING_KEY: &str = "guard.threshold.ceiling";
pub const WEIGHT_OPERATOR_KEY: &str = "guard.threshold.weight.operator";
pub const WEIGHT_SESSION_REPLY_KEY: &str = "guard.threshold.weight.session_reply";
pub const STEERER_BAR_KEY: &str = "guard.threshold.steerer_bar";
pub const PROPOSER_SOURCES_KEY: &str = "directives.proposer.sources";
pub const PROPOSER_WINDOW_DAYS_KEY: &str = "directives.proposer.window_days";
pub const PROPOSER_MIN_SESSIONS_KEY: &str = "directives.proposer.min_sessions";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CrossSessionSettings {
    pub threshold_mode: String,
    pub threshold_min_labelled: i64,
    pub hysteresis: f64,
    pub cooldown_days: i64,
    pub ceiling: f64,
    pub weight_operator: f64,
    pub weight_session_reply: f64,
    pub steerer_bar: f64,
    pub proposer_sources: Vec<String>,
    pub proposer_window_days: i64,
    pub min_sessions: i64,
}

impl Default for CrossSessionSettings {
    fn default() -> Self {
        Self {
            threshold_mode: "off".to_owned(),
            threshold_min_labelled: 30,
            hysteresis: 0.05,
            cooldown_days: 7,
            ceiling: 0.95,
            weight_operator: 1.0,
            weight_session_reply: 1.0,
            steerer_bar: 0.75,
            proposer_sources: vec!["repeated_directive".to_owned()],
            proposer_window_days: 30,
            min_sessions: 2,
        }
    }
}

fn int(v: &serde_json::Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

fn float(v: &serde_json::Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

fn text(v: &serde_json::Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

fn list(v: &serde_json::Value) -> Option<Vec<String>> {
    v.as_array().map(|a| {
        a.iter()
            .filter_map(|x| x.as_str().map(str::to_owned))
            .collect()
    })
}

impl CrossSessionSettings {
    pub fn is_ours(key: &str) -> bool {
        key.starts_with("guard.threshold.") || key.starts_with("directives.")
    }

    pub fn from_rows<'a>(rows: impl IntoIterator<Item = (&'a str, &'a serde_json::Value)>) -> Self {
        let mut s = Self::default();
        for (key, v) in rows {
            s.apply(key, v);
        }
        s
    }

    fn apply(&mut self, key: &str, v: &serde_json::Value) {
        match key {
            THRESHOLD_MODE_KEY => {
                self.threshold_mode = text(v)
                    .filter(|m| m == "apply")
                    .unwrap_or_else(|| "off".to_owned())
            }
            THRESHOLD_MIN_LABELLED_KEY => self.threshold_min_labelled = int(v).unwrap_or(30).max(1),
            HYSTERESIS_KEY => self.hysteresis = float(v).unwrap_or(0.05).clamp(0.0, 0.5),
            COOLDOWN_DAYS_KEY => self.cooldown_days = int(v).unwrap_or(7).max(0),
            CEILING_KEY => self.ceiling = float(v).unwrap_or(0.95).clamp(0.5, 1.0),
            WEIGHT_OPERATOR_KEY => self.weight_operator = float(v).unwrap_or(1.0).clamp(0.0, 1.0),
            WEIGHT_SESSION_REPLY_KEY => {
                self.weight_session_reply = float(v).unwrap_or(1.0).clamp(0.0, 1.0)
            }
            STEERER_BAR_KEY => self.steerer_bar = float(v).unwrap_or(0.75).clamp(0.5, 0.99),
            PROPOSER_SOURCES_KEY => self.proposer_sources = list(v).unwrap_or_default(),
            PROPOSER_WINDOW_DAYS_KEY => self.proposer_window_days = int(v).unwrap_or(30).max(1),
            PROPOSER_MIN_SESSIONS_KEY => self.min_sessions = int(v).unwrap_or(2).max(1),
            _ => {}
        }
    }

    pub fn source_weight(&self, source: &str) -> f64 {
        match source {
            "operator" => self.weight_operator,
            "session_reply" => self.weight_session_reply,
            _ => 0.0,
        }
    }

    pub fn source_enabled(&self, source: &str) -> bool {
        self.proposer_sources.iter().any(|s| s == source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cross_session_settings_default_off_and_parse() {
        let d = CrossSessionSettings::default();
        assert_eq!(d.threshold_mode, "off");
        assert!(d.source_enabled("repeated_directive"));
        let apply = serde_json::json!("apply");
        let bogus = serde_json::json!("shadow");
        let s = CrossSessionSettings::from_rows([(THRESHOLD_MODE_KEY, &apply)]);
        assert_eq!(s.threshold_mode, "apply");
        let s = CrossSessionSettings::from_rows([(THRESHOLD_MODE_KEY, &bogus)]);
        assert_eq!(s.threshold_mode, "off");
    }

    #[test]
    fn source_weights_clamp_and_ignore_an_unknown_source() {
        let d = CrossSessionSettings::default();
        assert_eq!(d.source_weight("operator"), 1.0);
        assert_eq!(d.source_weight("unknown"), 0.0);
        let too_big = serde_json::json!(7.0);
        let s = CrossSessionSettings::from_rows([(WEIGHT_SESSION_REPLY_KEY, &too_big)]);
        assert_eq!(s.source_weight("session_reply"), 1.0);
    }
}
