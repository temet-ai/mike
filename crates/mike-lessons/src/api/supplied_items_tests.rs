use chrono::{Datelike, TimeZone, Utc};

use super::{figures_answer, week_start};
use crate::store::persistence::supplied_items::SupplyFigure;

#[test]
fn week_start_is_the_monday_of_the_week_given() -> anyhow::Result<()> {
    let start = week_start(Some("2026-11-12")).map_err(anyhow::Error::msg)?;
    assert_eq!(
        start,
        Utc.with_ymd_and_hms(2026, 11, 9, 0, 0, 0)
            .single()
            .ok_or_else(|| anyhow::anyhow!("date"))?
    );
    assert_eq!(
        week_start(None).map_err(anyhow::Error::msg)?.weekday(),
        chrono::Weekday::Mon
    );
    Ok(())
}

#[test]
fn week_start_names_the_bad_input() {
    let Err(message) = week_start(Some("12/11/2026")) else {
        panic!("a non-ISO date was accepted");
    };
    assert!(message.contains("12/11/2026"));
}
