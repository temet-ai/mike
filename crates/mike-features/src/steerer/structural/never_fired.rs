use std::collections::HashSet;

pub struct NeverFiredRule {
    pub name: &'static str,
    pub declared: &'static [&'static str],
}

pub const FLEET_EVENT_KIND: NeverFiredRule = NeverFiredRule {
    name: "fleet event kind",
    declared: &[
        "seat_woken",
        "seat_process_gone",
        "floor_passed",
        "tree_broken_by",
    ],
};

pub struct NeverFiredFinding {
    pub rule_name: &'static str,
    pub never_observed: Vec<&'static str>,
    pub total_observations: i64,
}

fn diff_never_fired(
    rule: &NeverFiredRule,
    observed: &[String],
    total_observations: i64,
) -> NeverFiredFinding {
    let observed_set: HashSet<&str> = observed.iter().map(|s| s.as_str()).collect();
    let never_observed = rule
        .declared
        .iter()
        .copied()
        .filter(|kind| !observed_set.contains(kind))
        .collect();
    NeverFiredFinding {
        rule_name: rule.name,
        never_observed,
        total_observations,
    }
}

pub async fn check_never_written_fleet_event_kind(
    pool: &sqlx::PgPool,
    rule: &NeverFiredRule,
    window_days: i32,
) -> Result<NeverFiredFinding, sqlx::Error> {
    let rows = sqlx::query!(
        r#"
        SELECT kind AS "kind!", count(*) AS "written!"
          FROM launch.fleet_events
         WHERE occurred_at > now() - make_interval(days => $1)
         GROUP BY kind
        "#,
        window_days
    )
    .fetch_all(pool)
    .await?;

    let observed: Vec<String> = rows.iter().map(|row| row.kind.clone()).collect();
    let total_observations = rows.iter().map(|row| row.written).sum();
    Ok(diff_never_fired(rule, &observed, total_observations))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_fired_diff_flags_a_declared_value_absent_from_observed() {
        let rule = NeverFiredRule {
            name: "test rule",
            declared: &["a", "b", "c"],
        };
        let observed = vec!["a".to_owned(), "b".to_owned()];
        let finding = diff_never_fired(&rule, &observed, 42);
        assert_eq!(finding.never_observed, vec!["c"]);
        assert_eq!(finding.total_observations, 42);
    }

    #[test]
    fn never_fired_diff_reports_clean_when_every_declared_value_was_observed() {
        let rule = NeverFiredRule {
            name: "test rule",
            declared: &["a", "b"],
        };
        let observed = vec!["b".to_owned(), "a".to_owned(), "a".to_owned()];
        let finding = diff_never_fired(&rule, &observed, 3);
        assert!(finding.never_observed.is_empty());
    }
}
