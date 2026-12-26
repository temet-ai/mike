use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::super::fetch::{Window, is_missing_object_code, read_only};
use super::comparisons::{Opportunity, compare};

const OPPORTUNITIES: &str = include_str!("opportunities.sql");
const ASKED: &str = include_str!("asked.sql");
const STATEMENT_TIMEOUT_MS: &str = "60000";
const QUERY_CANCELED: &str = "57014";
const LOCK_NOT_AVAILABLE: &str = "55P03";
const MEASURE: &str = "observational_comparison";

const LIMITS: [&str; 9] = [
    "The selector holds back the lessons it expects a session not to use, so tasks that were given a lesson differ from the start from tasks it was held back from. A lesson that a draw let through is no fair match either: the chance in that draw differs between sessions and is seldom recorded for a lesson that stayed back.",
    "Only a lesson that opens with a situation is asked whether that situation has come up. Every other lesson is left out.",
    "Lessons dropped before the selector was asked are counted for each selection but not named, so they cannot be compared.",
    "Without a verdict, a reaction or a check recorded before the window ended, the outcome is unknown. A verdict by mike's own model counts as unknown.",
    "A check has passed when its exit status says so. A failure that a pipe hides reads as a pass.",
    "Sessions are joined through the parent mike recorded. Work handed to a worker without that link counts as its own task.",
    "The revision is read from the first 700 characters of a lesson, which is what the selector was shown.",
    "The medians are for the whole turn. They are not the cost of the lesson.",
    "With many lessons side by side, some differences will look real by chance.",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
struct Asked {
    lessons: i64,
    situation_came_up: i64,
    situation_absent: i64,
    situation_not_recorded: i64,
}

async fn records(pool: &PgPool, window: &Window) -> Result<(Asked, Vec<Opportunity>), sqlx::Error> {
    let mut tx = read_only(pool).await?;
    sqlx::query("SELECT set_config('statement_timeout', $1, true)")
        .bind(STATEMENT_TIMEOUT_MS)
        .execute(&mut *tx)
        .await?;
    let asked = sqlx::query_as::<_, Asked>(ASKED)
        .bind(window.start)
        .bind(window.end)
        .fetch_one(&mut *tx)
        .await?;
    let opportunities = sqlx::query_as::<_, Opportunity>(OPPORTUNITIES)
        .bind(window.start)
        .bind(window.end)
        .fetch_all(&mut *tx)
        .await?;
    tx.rollback().await?;
    Ok((asked, opportunities))
}

fn unavailable_because(code: &str) -> Option<&'static str> {
    match code {
        QUERY_CANCELED => Some("the read ran over its time limit"),
        LOCK_NOT_AVAILABLE => Some("a table was locked"),
        code if is_missing_object_code(code) => {
            Some("the database does not have the tables or columns it reads")
        }
        _ => None,
    }
}

pub(super) async fn comparisons(pool: &PgPool, window: &Window) -> Result<Value> {
    match records(pool, window).await {
        Ok((asked, opportunities)) => {
            let (tasks, groups) = compare(&opportunities);
            Ok(json!({
                "measure": MEASURE,
                "state": "read",
                "asked": asked,
                "tasks": tasks,
                "groups": groups,
                "limits": LIMITS,
            }))
        }
        Err(error) => {
            let reason = error
                .as_database_error()
                .and_then(|database| database.code())
                .and_then(|code| unavailable_because(&code));
            match reason {
                Some(reason) => Ok(json!({
                    "measure": MEASURE,
                    "state": "unavailable",
                    "reason": reason,
                })),
                None => Err(error).context("comparing given and held back lessons failed"),
            }
        }
    }
}

#[cfg(test)]
#[path = "read_tests.rs"]
mod tests;
