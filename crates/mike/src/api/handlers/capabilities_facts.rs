use super::capabilities::CapabilityOut;
use crate::mike_state::{Alerts, Fact};
use crate::web_base::capability::CapabilityRow;

fn row_of(fact: &Fact) -> CapabilityRow {
    CapabilityRow {
        id: fact.id,
        label: fact.label,
        state: fact.state,
        detail: fact.detail.clone(),
        fix: fact.fix.clone(),
    }
}

pub(crate) fn placeholder(id: &'static str, label: &'static str) -> CapabilityRow {
    CapabilityRow {
        id,
        label,
        state: crate::web_base::capability::CapabilityState::Off,
        detail: String::new(),
        fix: String::new(),
    }
}

pub(crate) fn merge(alerts: &Alerts, rows: Vec<CapabilityRow>) -> Vec<CapabilityOut> {
    let session: Vec<&Fact> = alerts
        .facts
        .iter()
        .filter(|fact| fact.affects_sessions)
        .collect();
    let mut merged: Vec<CapabilityOut> = rows
        .into_iter()
        .map(|row| match session.iter().find(|fact| fact.id == row.id) {
            Some(fact) => CapabilityOut {
                row: row_of(fact),
                affects_sessions: true,
            },
            None => CapabilityOut {
                row,
                affects_sessions: false,
            },
        })
        .collect();
    let placed: Vec<&str> = merged.iter().map(|out| out.row.id).collect();
    merged.extend(
        session
            .iter()
            .filter(|fact| !placed.contains(&fact.id))
            .map(|fact| CapabilityOut {
                row: row_of(fact),
                affects_sessions: true,
            }),
    );
    merged
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;
    use crate::web_base::capability::CapabilityState;

    fn fact(id: &'static str, state: CapabilityState, affects_sessions: bool) -> Fact {
        Fact {
            id,
            label: id,
            state,
            affects_sessions,
            known: true,
            detail: String::new(),
            fix: String::new(),
            observed_at: Utc::now(),
        }
    }

    #[test]
    fn merge_counts_exactly_the_session_facts_health_counts() {
        let alerts = crate::mike_state::evaluate(
            &crate::mike_state::MikeState::default(),
            &crate::mike_state::Local {
                facts: [
                    fact("persistence", CapabilityState::Degraded, true),
                    fact("judge_backlog", CapabilityState::Degraded, false),
                ]
                .into_iter()
                .map(|fact| (fact.id, fact))
                .collect(),
            },
            Utc::now(),
        );
        let rows = vec![CapabilityRow {
            id: "weasel_intercept",
            label: "Weasel intercept",
            state: CapabilityState::Inert,
            detail: String::new(),
            fix: String::new(),
        }];
        let merged = merge(&alerts, rows);
        let counted = merged
            .iter()
            .filter(|out| {
                out.affects_sessions
                    && matches!(
                        out.row.state,
                        CapabilityState::Degraded | CapabilityState::Inert
                    )
            })
            .count();
        assert_eq!(alerts.status, "degraded");
        assert_eq!(counted, alerts.alerts.len());
        assert!(
            merged
                .iter()
                .any(|out| out.row.id == "weasel_intercept" && !out.affects_sessions)
        );
    }
}
