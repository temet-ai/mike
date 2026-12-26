use chrono::Utc;
use serde_json::json;

use super::*;
use crate::wright::watch::logs::parse_line;

const CHECKOUT: &str = "crates/mike-fleet/src/change_record/watch/checkout.rs";

fn logged(target: &str, at: (&str, u64), message: &str, error: Option<&str>) -> LogLine {
    let mut fields = json!({ "message": message });
    if let Some(error) = error {
        fields["error"] = json!(error);
    }
    let raw = json!({
        "timestamp": Utc::now().to_rfc3339(),
        "level": "WARN",
        "fields": fields,
        "target": target,
        "filename": at.0,
        "line_number": at.1,
    });
    parse_line(&raw.to_string()).unwrap_or_else(|| LogLine {
        at: Utc::now(),
        level: String::new(),
        target: String::new(),
        message: String::new(),
        raw: String::new(),
        origin: None,
    })
}

fn names(lines: &[LogLine]) -> Vec<(String, usize)> {
    grouped(lines.iter())
        .into_iter()
        .map(|((_, event), hits)| (event, hits.len()))
        .collect()
}

#[test]
fn site_of_a_dependency_leaves_out_where_this_machine_keeps_it() {
    let at = "/home/me/.cargo/registry/src/index.crates.io-1949/sqlx-core-0.8.6/src/pool.rs";
    let known = Identity::of(&logged("sqlx_core::pool", (at, 7), "slow", None));
    assert_eq!(known.site.as_deref(), Some("sqlx-core-0.8.6/src/pool.rs:7"));
}

#[test]
fn grouped_joins_the_other_words_of_one_statement() {
    let line = |place: &str| {
        let message = format!("change record: {place} could not be read");
        logged("mike_fleet::watch", (CHECKOUT, 40), &message, None)
    };
    assert_eq!(
        names(&[line("main"), line("tether"), line("main")]),
        [("change record: … could not be read".to_owned(), 3)]
    );
}

#[test]
fn grouped_keeps_two_failures_of_one_statement_apart() {
    let line = |error: &str| {
        let message = "session input failed";
        logged("mike_features::jobs", (CHECKOUT, 40), message, Some(error))
    };
    let found = names(&[line("deadlock detected"), line("lock timeout")]);
    assert_eq!(found.len(), 2, "{found:?}");
}

#[test]
fn grouped_keeps_alike_words_of_two_statements_apart() {
    let line = |number: u64, what: &str| {
        let message = format!("change record: {what} could not be read");
        logged("mike_fleet::watch", (CHECKOUT, number), &message, None)
    };
    let found = names(&[line(40, "refs"), line(90, "paths")]);
    assert_eq!(found.len(), 2, "{found:?}");
}
