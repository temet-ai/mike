use super::snapshot::CrossSessionSnapshot;

pub fn effective_fire_threshold(
    snapshot: &CrossSessionSnapshot,
    steerer_id: i64,
    static_threshold: f32,
) -> f32 {
    if snapshot.settings.threshold_mode != "apply" {
        return static_threshold;
    }
    snapshot
        .fire_thresholds
        .iter()
        .find(|t| t.steerer_id == steerer_id)
        .map_or(static_threshold, |t| t.applied_threshold)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::persistence::cross_session::ThresholdRow;

    fn row(steerer_id: i64, value: f32) -> ThresholdRow {
        ThresholdRow {
            id: 1,
            steerer_id,
            question: "fire".to_owned(),
            scope: "global".to_owned(),
            project_id: None,
            computed_at: chrono::Utc::now(),
            rollup_id: 1,
            applied_threshold: value,
            decision: "applied".to_owned(),
            detail: serde_json::json!({}),
        }
    }

    #[test]
    fn effective_fire_threshold_uses_the_calibrated_value_only_in_apply_mode() {
        let mut s = CrossSessionSnapshot {
            fire_thresholds: vec![row(6, 0.88)],
            ..CrossSessionSnapshot::default()
        };
        assert_eq!(effective_fire_threshold(&s, 6, 0.7), 0.7);
        s.settings.threshold_mode = "apply".to_owned();
        assert_eq!(effective_fire_threshold(&s, 6, 0.7), 0.88);
        assert_eq!(effective_fire_threshold(&s, 15, 0.7), 0.7);
    }
}
