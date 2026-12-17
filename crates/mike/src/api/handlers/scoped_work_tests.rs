use chrono::{TimeDelta, Utc};
use serde_json::Value;

use super::super::capabilities_facts::merge;
use super::*;
use crate::mike_state::{Local, MikeState, evaluate};

fn actor(name: &str, problems: &[&str]) -> ActorWork {
    ActorWork {
        actor: name.to_owned(),
        ready: Some(2),
        refused: Some(1),
        waiting: Some(26),
        oldest_ready_secs: Some(600.0),
        oldest_held_secs: Some(54_000.0),
        p95_secs: Some(91.5),
        calls: 328,
        repeated_calls: 30,
        problems: problems.iter().map(|p| (*p).to_owned()).collect(),
        ..ActorWork::default()
    }
}

fn shown(work: &WorkState) -> anyhow::Result<Value> {
    let now = Utc::now();
    let alerts = evaluate(&MikeState::default(), &Local::default(), now).with_work(work, now);
    let rows = with_work(merge(&alerts, vec![scoped_work_row(work, now)]), work, now);
    let rows = serde_json::to_value(rows)?;
    rows.as_array()
        .and_then(|rows| rows.iter().find(|row| row["id"] == ID))
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("no scoped_work row"))
}

#[test]
fn scoped_work_row_lists_every_actor() -> anyhow::Result<()> {
    let work = WorkState {
        read_at: Some(Utc::now()),
        actors: vec![
            actor("turn_judge", &[]),
            actor("fleet_steerer", &["held_too_long"]),
        ],
    };
    let row = shown(&work)?;
    assert_eq!(row["state"], "degraded");
    assert_eq!(
        row["detail"],
        "fleet_steerer: 1 refused and 26 waiting, the oldest for 15 h"
    );
    for (index, name) in ["turn_judge", "fleet_steerer"].into_iter().enumerate() {
        let figures = &row["work"][index];
        assert_eq!(figures["actor"], name);
        assert_eq!(figures["ready"], 2);
        assert_eq!(figures["oldest_ready_secs"], 600.0);
        assert_eq!(figures["repeated_calls"], 30);
        assert_eq!(figures["p95_secs"], 91.5);
    }
    assert_eq!(row["work"][0]["problems"], serde_json::json!([]));

    let healthy = WorkState {
        actors: vec![actor("turn_judge", &[])],
        ..work
    };
    let row = shown(&healthy)?;
    assert_eq!(row["state"], "active");
    assert_eq!(row["detail"], "1 actors, none needs attention");
    Ok(())
}

#[test]
fn scoped_work_row_read_long_ago_is_not_known_and_shows_no_figures() -> anyhow::Result<()> {
    let old = WorkState {
        read_at: Some(Utc::now() - TimeDelta::minutes(31)),
        actors: vec![actor("fleet_steerer", &["held_too_long"])],
    };
    let row = shown(&old)?;
    assert_eq!(row["state"], "active");
    let detail = row["detail"].as_str().unwrap_or_default();
    assert!(detail.contains("not known; last read at"), "{detail}");
    assert!(row.get("work").is_none(), "{row}");
    Ok(())
}
