use anyhow::{Context as _, Result};
use chrono::{DateTime, Utc};

use super::goal_end;

fn at(moment: &str) -> Result<DateTime<Utc>> {
    Ok(DateTime::parse_from_rfc3339(moment)
        .with_context(|| moment.to_owned())?
        .to_utc())
}

#[test]
fn goal_end_plain_end_is_read() -> Result<()> {
    let checkpoint = at("2026-12-23T10:30:00Z")?;
    for (goal, end) in [
        (
            "Until Friday 25 December 08:00 SAST no clacks tower waits more than half an hour",
            "2026-12-25T06:00:00Z",
        ),
        (
            "Use the week's allowance before 09:00 on 25 December 2026 on repairs of the Drum",
            "2026-12-25T21:00:00Z",
        ),
        (
            "Mend the Mended Drum by 25 December 2026 SAST.",
            "2026-12-25T22:00:00Z",
        ),
        (
            "Count the coins by the end of December 25th, 2026 UTC",
            "2026-12-26T00:00:00Z",
        ),
        (
            "Watch the gate until 2026-12-25 17:30 UTC",
            "2026-12-25T17:30:00Z",
        ),
        (
            "Guard the gate until 24 Dec 08:00 UTC, then until 26 Dec 08:00 UTC",
            "2026-12-26T08:00:00Z",
        ),
        (
            "Keep watch until 2 January 08:00 UTC",
            "2027-01-02T08:00:00Z",
        ),
    ] {
        assert_eq!(goal_end(goal, checkpoint), Some(at(end)?), "{goal}");
    }
    Ok(())
}

#[test]
fn goal_end_without_a_year_is_the_one_nearest_the_checkpoint() -> Result<()> {
    let goal = "Guard the Opera House until 30 December 08:00 UTC";
    assert_eq!(
        goal_end(goal, at("2027-01-03T10:00:00Z")?),
        Some(at("2026-12-30T08:00:00Z")?)
    );
    Ok(())
}

#[test]
fn goal_end_date_that_is_not_a_plain_end_gives_none() -> Result<()> {
    let checkpoint = at("2026-12-23T10:30:00Z")?;
    for goal in [
        "",
        "Vetinari 2026-11-20: session data, memory and the post",
        "Every letter of the Post Office that was delivered on 22 to 25 December 2026 is closed",
        "Vetinari, 22 December 2026: \"draw and show the new stamps\"",
        "Phase 0 of the clacks, written on 2026-08-31",
        "The watch rota, widened by Vimes on 2026-11-15",
        "Light the towers on the night of 28 December 2026",
        "Every letter posted before 25 December 2026 is delivered",
        "Do not open the vault before 25 December 2026",
        "The figures from 1 December until 25 December are right",
        "The report on the week before 25 December 2026",
        "Mend the gate before the 25 December parade",
        "Mend the gate by 22 to 25 December 2026",
        "Mend the gate by 31 February 2026",
        "Sort the mail by street before noon",
    ] {
        assert_eq!(goal_end(goal, checkpoint), None, "{goal}");
    }
    Ok(())
}
