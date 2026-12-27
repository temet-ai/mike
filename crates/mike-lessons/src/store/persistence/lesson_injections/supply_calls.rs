use super::super::PersistError;
use crate::lesson_delivery::considered::ConsideredRow;

const RECORD_SUPPLY_CALL: &str = include_str!("record_supply_call.sql");

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SupplyTally {
    pub pool: i32,
    pub not_injection: i32,
    pub agent: i32,
    pub own: i32,
    pub held: i32,
    pub topic_withheld: i32,
    pub jev_held_earlier: i32,
    pub below_floor: i32,
    pub situation_held: i32,
    pub unlikely: i32,
    pub over_budget: i32,
    pub jev_held: i32,
    pub not_yet: i32,
    pub no_answer: i32,
    pub best_score: Option<f32>,
    pub best_probability: Option<f32>,
    pub floor: Option<f32>,
    pub semantic_ready: Option<bool>,
    pub supplied: i32,
    pub considered: Vec<ConsideredRow>,
    pub model_assignments: Vec<(i64, crate::lesson_cache::assignment::Assignment)>,
}

#[derive(Debug, Clone)]
pub struct SupplyCall {
    pub session_uuid: String,
    pub route: &'static str,
    pub tally: SupplyTally,
    pub reason: &'static str,
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn record_lesson_supply_call(self, call: &SupplyCall) -> Result<bool, PersistError> {
        crate::metrics::time_db("record_lesson_supply_call", async move {
            let tally = &call.tally;
            let done = sqlx::query(RECORD_SUPPLY_CALL)
                .bind(&call.session_uuid)
                .bind(call.route)
                .bind(tally.pool)
                .bind(tally.not_injection)
                .bind(tally.agent)
                .bind(tally.own)
                .bind(tally.held)
                .bind(tally.topic_withheld)
                .bind(tally.jev_held_earlier)
                .bind(tally.below_floor)
                .bind(tally.over_budget)
                .bind(tally.jev_held)
                .bind(tally.best_score)
                .bind(tally.floor)
                .bind(tally.semantic_ready)
                .bind(tally.supplied)
                .bind(call.reason)
                .bind(tally.situation_held)
                .bind(tally.unlikely)
                .bind(tally.best_probability)
                .bind(tally.not_yet)
                .bind(tally.no_answer)
                .execute(&self.pool)
                .await?;
            Ok(done.rows_affected() > 0)
        })
        .await
    }
}
