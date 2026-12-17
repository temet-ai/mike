use chrono::{TimeDelta, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use super::answer;
use crate::api::handlers::health_state_tests::machine_row;
use crate::mike_state::work::WorkState;
use crate::mike_state::{Local, MikeState, SettingsInForce, evaluate};
use crate::store::persistence::state::mike_now::WorkerRoleRow;

fn read_at_age(age_secs: Option<i64>) -> anyhow::Result<Value> {
    let now = Utc::now();
    let machine = Uuid::new_v4();
    let mut row = machine_row(machine, json!([]), json!([]));
    row.role_counts = json!({"holder_down": 1});
    let mike = MikeState {
        read_at: age_secs.map(|age| now - TimeDelta::seconds(age)),
        machine: Some(machine),
        machines: vec![row],
        roles: vec![WorkerRoleRow {
            role: "steerer".to_owned(),
            status: "holder_down".to_owned(),
            ..WorkerRoleRow::default()
        }],
    };
    let alerts = evaluate(&mike, &Local::default(), now);
    let work = WorkState::default();
    let shown = answer(&SettingsInForce::default(), &mike, &work, alerts, now);
    Ok(serde_json::to_value(shown)?)
}

#[test]
fn mike_state_shows_old_roles_as_not_known() -> anyhow::Result<()> {
    let fresh = read_at_age(Some(10))?;
    assert_eq!(fresh["roles_known"], true);
    assert_eq!(fresh["roles"][0]["status"], "holder_down");
    assert_eq!(
        fresh["machines"][0]["role_counts"],
        json!({"holder_down": 1})
    );
    let summary = &fresh["state"]["roles"];
    assert_eq!(summary["known"], true);
    assert_eq!(summary["counts"], json!({"holder_down": 1}));
    assert_eq!(summary["flagged"][0]["role"], "steerer");

    for age in [Some(121), None] {
        let old = read_at_age(age)?;
        assert_eq!(old["roles_known"], false);
        assert_eq!(old["roles_read_at"].is_string(), age.is_some());
        assert_eq!(old["roles"], Value::Null);
        assert_eq!(old["machines"][0]["role_counts"], Value::Null);
        let summary = &old["state"]["roles"];
        assert_eq!(summary["known"], false);
        assert_eq!(summary["read_at"].is_string(), age.is_some());
        assert_eq!(summary["counts"], Value::Null);
        assert_eq!(summary["flagged"], Value::Null);
        assert!(!old.to_string().contains("holder_down"), "{old}");
    }
    Ok(())
}
