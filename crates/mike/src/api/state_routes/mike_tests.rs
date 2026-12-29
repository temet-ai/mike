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
        failing: crate::mike_state::cache::FailingNow::default(),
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

fn shown(answer: &Value) -> Value {
    json!({
        "known": [answer["roles_known"], answer["state"]["roles"]["known"]],
        "read": [answer["roles_read_at"].is_string(), answer["state"]["roles"]["read_at"].is_string()],
        "status": answer["roles"][0]["status"],
        "counts": [answer["machines"][0]["role_counts"], answer["state"]["roles"]["counts"]],
        "flagged": answer["state"]["roles"]["flagged"][0]["role"],
    })
}

#[test]
fn mike_state_shows_old_roles_as_not_known() -> anyhow::Result<()> {
    let counts = json!({"holder_down": 1});
    assert_eq!(
        shown(&read_at_age(Some(10))?),
        json!({
            "known": [true, true],
            "read": [true, true],
            "status": "holder_down",
            "counts": [counts, counts],
            "flagged": "steerer",
        })
    );
    for age in [Some(121), None] {
        let old = read_at_age(age)?;
        let was_read = age.is_some();
        assert_eq!(
            shown(&old),
            json!({
                "known": [false, false],
                "read": [was_read, was_read],
                "status": null,
                "counts": [null, null],
                "flagged": null,
            })
        );
        assert!(!old.to_string().contains("holder_down"), "{old}");
    }
    Ok(())
}
