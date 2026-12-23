use crate::store::persistence::steerer_repo::SteererPersist as _;
use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use super::fire_pass::plan_fire_rows;
use super::snapshot::CrossSessionSnapshot;
use super::threshold::{DecisionInputs, calibrate_threshold, decide_threshold};
use super::weighting::{Weighted, by_source_json};
use crate::features_settings::cross_session::CrossSessionSettings;
use crate::store::persistence::cross_session::{RollupRef, ThresholdWrite};
use crate::store::persistence::{PersistError, PersistHandle};

pub struct RowSpec<'a> {
    pub steerer_id: i64,
    pub steerer_name: &'a str,
    pub rollup: RollupRef,
    pub bar: f64,
    pub floor: f64,
    pub static_threshold: f32,
    pub previous: Option<(f32, DateTime<Utc>)>,
    pub now: DateTime<Utc>,
}

pub fn build_row(
    settings: &CrossSessionSettings,
    spec: &RowSpec<'_>,
    weighted: &Weighted,
) -> ThresholdWrite {
    let min_n = settings.threshold_min_labelled as f64;
    let candidate = calibrate_threshold(
        &weighted.bins,
        spec.bar,
        spec.floor,
        settings.ceiling,
        min_n,
    );
    let current = spec.previous.map_or(spec.static_threshold, |p| p.0);
    let decision = decide_threshold(&DecisionInputs {
        current,
        candidate,
        enough_labelled: weighted.n_weighted >= min_n,
        mode: &settings.threshold_mode,
        hysteresis: settings.hysteresis,
        cooldown_days: settings.cooldown_days,
        last_applied_at: spec.previous.map(|p| p.1),
        now: spec.now,
    });
    let applied = if decision.code() == "applied" {
        candidate.unwrap_or(current)
    } else {
        current
    };
    let detail = json!({
        "steerer": spec.steerer_name,
        "bins": weighted.bins,
        "previous_threshold": current,
        "by_source": by_source_json(&weighted.totals, settings),
        "n_weighted": weighted.n_weighted,
    });
    ThresholdWrite {
        steerer_id: spec.steerer_id,
        question: "fire".to_owned(),
        scope: "global".to_owned(),
        project_id: None,
        rollup_id: spec.rollup.id,
        rollup_finished_at: spec.rollup.finished_at,
        window_start: spec.now - Duration::days(30),
        window_end: spec.now,
        label_basis: "weighted_by_source".to_owned(),
        question_mode: "append".to_owned(),
        threshold_mode: settings.threshold_mode.clone(),
        n_labelled: i32::try_from(weighted.n_raw).unwrap_or(i32::MAX),
        precision_bar: spec.bar,
        threshold_floor: spec.floor as f32,
        threshold_ceiling: settings.ceiling as f32,
        static_threshold: spec.static_threshold,
        candidate_threshold: candidate,
        applied_threshold: applied,
        decision: decision.code().to_owned(),
        detail,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub async fn run_threshold_pass(
    persist: &PersistHandle,
    snapshot: &CrossSessionSnapshot,
    now: DateTime<Utc>,
) -> Result<Vec<i64>, PersistError> {
    let Some(rollup) = snapshot.rollup else {
        return Ok(Vec::new());
    };
    let rows = plan_fire_rows(persist, snapshot, rollup, now).await?;
    persist.steerer().insert_threshold_rows(&rows).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cross_session::weighting::{BinInput, Tally, weigh};

    fn weighted(edge_n: &[(f64, f64, f64)]) -> Weighted {
        let inputs: Vec<BinInput> = edge_n
            .iter()
            .map(|(edge, k, n)| BinInput {
                lower_edge: *edge,
                sources: [("operator".to_owned(), Tally { k: *k, n: *n })].into(),
            })
            .collect();
        weigh(&inputs, &CrossSessionSettings::default())
    }

    fn spec(rollup: RollupRef) -> RowSpec<'static> {
        RowSpec {
            steerer_id: 6,
            steerer_name: "monitor-over-sleep",
            rollup,
            bar: 0.75,
            floor: 0.6,
            static_threshold: 0.7,
            previous: None,
            now: Utc::now(),
        }
    }

    fn rollup() -> RollupRef {
        RollupRef {
            id: 9,
            finished_at: Utc::now(),
        }
    }

    fn apply_settings() -> CrossSessionSettings {
        CrossSessionSettings {
            threshold_mode: "apply".to_owned(),
            ..CrossSessionSettings::default()
        }
    }

    #[test]
    fn build_row_with_labels_but_no_bin_clearing_the_bar_is_below_bar() {
        let row = build_row(
            &apply_settings(),
            &spec(rollup()),
            &weighted(&[(0.95, 20.0, 40.0), (0.9, 5.0, 10.0)]),
        );
        assert_eq!(row.decision, "below_bar");
        assert_eq!(row.n_labelled, 50);
        assert!((row.applied_threshold - 0.7).abs() < 1e-6);
        assert_eq!(row.label_basis, "weighted_by_source");
        assert_eq!(row.detail["steerer"], "monitor-over-sleep");
    }

    #[test]
    fn build_row_with_too_few_labels_is_insufficient() {
        let row = build_row(
            &apply_settings(),
            &spec(rollup()),
            &weighted(&[(0.95, 3.0, 3.0)]),
        );
        assert_eq!(row.decision, "insufficient");
        assert_eq!(row.candidate_threshold, None);
    }

    #[test]
    fn build_row_with_a_clearing_bin_applies_it_within_bounds() {
        let row = build_row(
            &apply_settings(),
            &spec(rollup()),
            &weighted(&[(0.95, 45.0, 45.0), (0.9, 38.0, 40.0)]),
        );
        assert_eq!(row.decision, "applied");
        assert!((row.applied_threshold - 0.9).abs() < 1e-6);
        assert_eq!(row.detail["by_source"]["operator"]["n"], 85.0);
    }
}
