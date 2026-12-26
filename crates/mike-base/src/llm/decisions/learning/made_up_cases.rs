use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use tokio::sync::{Mutex, MutexGuard};

use super::case::Evidence;
use super::replay::todays;
use super::run_store::Asked;
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;

static MODELS_IN_FORCE: Mutex<()> = Mutex::const_new(());

pub async fn alone_with_the_models_in_force() -> MutexGuard<'static, ()> {
    MODELS_IN_FORCE.lock().await
}

pub fn alone_with_the_models_in_force_now() -> MutexGuard<'static, ()> {
    MODELS_IN_FORCE.blocking_lock()
}

pub struct Dice(pub u64);

impl Dice {
    pub fn share(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as f64 / f64::from(1_u32 << 31)
    }
}

pub fn day(day: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::days(20_000 + day)
}

pub fn evidence(id: i64, at: DateTime<Utc>, features: Value, target: &str) -> Evidence {
    Evidence {
        id,
        item_key: format!("case:{id}"),
        group_key: format!("session:{id}"),
        family: None,
        decided_at: at,
        known_at: at + Duration::hours(1),
        features,
        target: target.to_owned(),
        incumbent: None,
        replayed: None,
        answerer: None,
        writer: "session".to_owned(),
        source: "receipt".to_owned(),
        source_version: 1,
        role: "fit".to_owned(),
        whole_point: true,
        ask: None,
        offered: None,
    }
}

pub fn yes_no(cases: i64, usual_is_right: f64) -> Vec<Evidence> {
    let mut dice = Dice(7);
    (0..cases)
        .map(|id| {
            let (signal, noise) = (dice.share(), dice.share());
            let yes = signal + 0.2 * dice.share() > 0.6;
            let kept = dice.share() < usual_is_right;
            let mut row = evidence(
                id,
                day(0) + Duration::hours(id * 60 * 24 / cases),
                json!({"signal": signal, "noise": noise, "always": 1.0}),
                if yes { "true" } else { "false" },
            );
            row.incumbent = Some((yes == kept).to_string());
            row
        })
        .collect()
}

pub fn ranked(cases: i64) -> Vec<Evidence> {
    let mut dice = Dice(11);
    (0..cases)
        .map(|id| {
            let offered = 2 + id % 3;
            let mut features = serde_json::Map::new();
            let mut best = (f64::NEG_INFINITY, String::new());
            for option in 0..offered {
                let (overlap, age) = (dice.share(), dice.share());
                let fits = 3.0 * overlap - age + 0.2 * dice.share();
                let key = format!("m{option}");
                features.insert(format!("opt/{key}/overlap"), json!(overlap));
                features.insert(format!("opt/{key}/age"), json!(age));
                if fits > best.0 {
                    best = (fits, key);
                }
            }
            let mut row = evidence(
                id,
                day(0) + Duration::hours(id * 60 * 24 / cases),
                Value::Object(features),
                &best.1,
            );
            row.incumbent = Some("m0".to_owned());
            let options: Vec<String> = (0..offered).map(|option| format!("m{option}")).collect();
            row.offered = Some(json!({"type": "choice", "options": options}));
            row
        })
        .collect()
}

pub async fn answered_by_todays_model(
    persist: &PersistHandle,
    asked: &Asked,
    overlay: &SettingsOverlay,
) -> anyhow::Result<()> {
    sqlx::query(include_str!("answered_for_tests.sql"))
        .bind(&asked.point)
        .bind(&asked.variant)
        .bind(&asked.axis)
        .bind(todays(asked, overlay).model)
        .execute(persist.pool())
        .await?;
    Ok(())
}
