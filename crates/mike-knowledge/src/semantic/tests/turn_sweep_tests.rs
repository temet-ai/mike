use super::*;

use chrono::TimeZone;

use crate::change_feed::ChangeFeed;
use crate::semantic::source_steps::SourceSteps;

const KEY: &str = "embedder-a";

fn ticket() -> SourceTicket {
    SourceSteps::ticket(&ChangeFeed::new())
}

fn at(hour: u32) -> anyhow::Result<DateTime<Utc>> {
    let start = Utc
        .with_ymd_and_hms(2026, 12, 1, 0, 0, 0)
        .single()
        .ok_or_else(|| anyhow::anyhow!("no such time"))?;
    Ok(start + Duration::hours(i64::from(hour)))
}

fn complete_pass(sweep: &mut TurnSweep, key: &str, now: DateTime<Utc>) -> Page {
    let first = sweep.page(key, ticket(), now);
    sweep.record(0, 0);
    first
}

#[test]
fn page_first_pass_reads_whole_history() -> anyhow::Result<()> {
    let mut sweep = TurnSweep::default();
    let page = sweep.page(KEY, ticket(), at(0)?);
    assert_eq!(
        page,
        Page {
            after_turn: 0,
            facts_built_from: None
        }
    );
    Ok(())
}

#[test]
fn page_after_complete_pass_reads_only_facts_built_since_it_began() -> anyhow::Result<()> {
    let mut sweep = TurnSweep::default();
    complete_pass(&mut sweep, KEY, at(0)?);
    let page = sweep.page(KEY, ticket(), at(1)?);
    assert_eq!(page.after_turn, 0);
    assert_eq!(page.facts_built_from, Some(at(0)? - FACTS_MARGIN));
    Ok(())
}

#[test]
fn page_after_incremental_passes_moves_the_bound_forward() -> anyhow::Result<()> {
    let mut sweep = TurnSweep::default();
    complete_pass(&mut sweep, KEY, at(0)?);
    complete_pass(&mut sweep, KEY, at(5)?);
    let page = sweep.page(KEY, ticket(), at(6)?);
    assert_eq!(page.facts_built_from, Some(at(5)? - FACTS_MARGIN));
    Ok(())
}

#[test]
fn page_a_day_after_full_pass_reads_whole_history_again() -> anyhow::Result<()> {
    let mut sweep = TurnSweep::default();
    complete_pass(&mut sweep, KEY, at(0)?);
    complete_pass(&mut sweep, KEY, at(12)?);
    let page = complete_pass(&mut sweep, KEY, at(24)?);
    assert_eq!(page.facts_built_from, None);
    let next = sweep.page(KEY, ticket(), at(25)?);
    assert_eq!(next.facts_built_from, Some(at(24)? - FACTS_MARGIN));
    Ok(())
}

#[test]
fn page_for_new_embedder_reads_whole_history() -> anyhow::Result<()> {
    let mut sweep = TurnSweep::default();
    complete_pass(&mut sweep, KEY, at(0)?);
    let page = sweep.page("embedder-b", ticket(), at(1)?);
    assert_eq!(page.facts_built_from, None);
    Ok(())
}

#[test]
fn record_nonempty_page_continues_after_last_turn_in_same_window() -> anyhow::Result<()> {
    let mut sweep = TurnSweep::default();
    complete_pass(&mut sweep, KEY, at(0)?);
    let first = sweep.page(KEY, ticket(), at(1)?);
    assert_eq!(sweep.record(3, 42), None);
    assert!(!sweep.between_passes());
    let second = sweep.page(KEY, ticket(), at(2)?);
    assert_eq!(second.after_turn, 42);
    assert_eq!(second.facts_built_from, first.facts_built_from);
    let done = sweep.record(0, 0);
    assert_eq!(done.map(|d| d.found), Some(3));
    assert!(sweep.between_passes());
    let third = sweep.page(KEY, ticket(), at(3)?);
    assert_eq!(third.after_turn, 0);
    assert_eq!(third.facts_built_from, Some(at(1)? - FACTS_MARGIN));
    Ok(())
}

#[test]
fn record_without_pass_completes_nothing() {
    let mut sweep = TurnSweep::default();
    assert_eq!(sweep.record(0, 0), None);
}
