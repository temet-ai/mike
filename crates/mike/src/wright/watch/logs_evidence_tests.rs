use serde_json::json;

use super::*;
use crate::store::persistence::test_support::acquire_ephemeral_db;
use crate::store::persistence::wright::NewLogLine;
use crate::wright::watch::logs::Origin;

const FILE: &str = "crates/mike-fleet/src/watch.rs";

fn line(machine: u128, minute: i64, number: u64, message: &str) -> LogLine {
    let raw = json!({
        "fields": { "message": message },
        "filename": FILE,
        "line_number": number,
    });
    LogLine {
        at: DateTime::UNIX_EPOCH + Duration::minutes(minute),
        level: "WARN".to_owned(),
        target: "mike_fleet::watch".to_owned(),
        message: message.to_owned(),
        raw: raw.to_string(),
        origin: Some(Origin {
            machine: Uuid::from_u128(machine),
            source: "mike-json".to_owned(),
        }),
    }
}

const REFS: &str = "change record: refs could not be read";
const PATHS: &str = "change record: paths could not be read";

fn targets(lines: &[LogLine]) -> Vec<String> {
    examples_of(lines)
        .into_iter()
        .map(|example| example.target)
        .collect()
}

#[test]
fn examples_one_statement_with_other_words_is_the_same_event() {
    let found = examples_of(&[line(1, 0, 40, REFS), line(1, 5, 40, PATHS)]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].target, "true");
    assert_eq!(
        found[0].decided_at,
        DateTime::UNIX_EPOCH + Duration::minutes(5)
    );
    assert!(found[0].features.get("site").is_none());
}

#[test]
fn examples_two_statements_that_ran_side_by_side_are_two_events() {
    let lines = [
        line(1, 0, 40, REFS),
        line(1, 5, 90, PATHS),
        line(1, 9, 40, REFS),
    ];
    assert_eq!(targets(&lines), ["false"]);
}

#[test]
fn examples_another_line_after_a_new_build_proves_nothing() {
    let moved = [line(1, 0, 40, REFS), line(1, 60, 43, PATHS)];
    assert!(targets(&moved).is_empty());
    let on_two_machines = [
        line(1, 0, 40, REFS),
        line(2, 5, 90, PATHS),
        line(1, 9, 40, REFS),
    ];
    assert!(targets(&on_two_machines).is_empty());
}

#[test]
fn examples_unlike_words_are_no_pair_to_decide() {
    let lines = [line(1, 0, 40, REFS), line(1, 0, 40, "pool timed out")];
    assert!(targets(&lines).is_empty());
}

#[tokio::test]
async fn own_lines_of_mikes_log_prove_pairs_without_a_running_log_check() -> anyhow::Result<()> {
    let folder = tempfile::tempdir()?;
    let written = |minute: i64, number: u64, level: &str, message: &str| {
        json!({
            "timestamp": DateTime::UNIX_EPOCH + Duration::minutes(minute),
            "level": level,
            "target": "mike_fleet::watch",
            "fields": { "message": message },
            "filename": FILE,
            "line_number": number,
        })
        .to_string()
    };
    let lines = [
        written(1, 40, "WARN", "an older line"),
        written(10, 40, "WARN", REFS),
        written(12, 90, "ERROR", PATHS),
        written(13, 91, "INFO", PATHS),
        written(14, 40, "WARN", REFS),
    ];
    std::fs::write(folder.path().join("mike.2026-12-27.log"), lines.join("\n"))?;
    let since = DateTime::UNIX_EPOCH + Duration::minutes(5);
    let own = own_lines(folder.path(), Uuid::from_u128(1), since)
        .await
        .map_err(anyhow::Error::msg)?;
    assert_eq!(own.len(), 3, "warnings and errors since then");
    assert_eq!(targets(&own), ["false"]);
    Ok(())
}

#[tokio::test]
async fn sync_keeps_a_proven_pair_once_as_evidence_for_part_of_the_point() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let now = Utc::now();
    let stored: Vec<NewLogLine> = [line(1, 0, 40, REFS), line(1, 1, 40, PATHS)]
        .into_iter()
        .map(|line| NewLogLine {
            source: "mike-json".to_owned(),
            at: now - Duration::minutes(5),
            level: line.level,
            target: line.target,
            message: line.message,
            raw: line.raw,
        })
        .collect();
    persist
        .web()
        .store_wright_log_lines(Uuid::from_u128(1), &stored, now - Duration::hours(1))
        .await?;

    assert_eq!(sync(&persist).await?.added, 1);
    assert_eq!(sync(&persist).await?.added, 0);
    let counted: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT target, role, whole_point FROM decisions.learning_evidence WHERE point = $1",
    )
    .bind(POINT)
    .fetch_all(persist.pool())
    .await?;
    assert_eq!(counted, [("true".to_owned(), "fit".to_owned(), false)]);
    persist.pool().close().await;
    db.cleanup().await
}
