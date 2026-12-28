use anyhow::{Context as _, Result};
use chrono::{DateTime, Utc};

use super::goal_end;
use crate::lesson_cache::keeper::GoalEnd;

fn at(moment: &str) -> Result<DateTime<Utc>> {
    Ok(DateTime::parse_from_rfc3339(moment)
        .with_context(|| moment.to_owned())?
        .to_utc())
}

#[test]
fn goal_end_date_with_a_clock_time_is_the_end() -> Result<()> {
    let checkpoint = at("2026-12-23T10:30:00Z")?;
    for (goal, earliest, latest) in [
        (
            "Until Friday 25 December 08:00 SAST no finished change of the clacks waits: \
             the towers' are read; the Post Office's are read.",
            "2026-12-25T06:00:00Z",
            "2026-12-25T06:00:00Z",
        ),
        (
            "Use the week's allowance before 09:00 on 25 December 2026 on fixes of the Drum",
            "2026-12-24T19:00:00Z",
            "2026-12-25T21:00:00Z",
        ),
        (
            "Watch the gate until 2026-12-25 17:30 UTC.",
            "2026-12-25T17:30:00Z",
            "2026-12-25T17:30:00Z",
        ),
        (
            "Guard the Opera House until 2nd January, at 08:00 GMT",
            "2027-01-02T08:00:00Z",
            "2027-01-02T08:00:00Z",
        ),
    ] {
        let end = GoalEnd {
            earliest: at(earliest)?,
            latest: at(latest)?,
        };
        assert_eq!(goal_end(goal, checkpoint), Some(end), "{goal}");
    }
    Ok(())
}

#[test]
fn goal_end_without_a_year_is_the_one_nearest_the_checkpoint() -> Result<()> {
    let goal = "Guard the Opera House until 30 December 08:00 UTC";
    let end = goal_end(goal, at("2027-01-03T10:00:00Z")?);
    assert_eq!(end.map(|end| end.latest), Some(at("2026-12-30T08:00:00Z")?));
    Ok(())
}

#[test]
fn goal_end_anything_less_plain_leaves_the_goal_open() -> Result<()> {
    let checkpoint = at("2026-12-23T10:30:00Z")?;
    for goal in [
        "",
        "Keep the old route until 2 January, then delete it and its tests",
        "Run the golem trial until 5 January and then decide whether to keep it",
        "Get the schema in by 28 December; the rest of the split follows in January",
        "Ship the stamps by 25 December",
        "Vetinari 2026-11-20: session data, memory and the post",
        "Every letter delivered on 22 to 25 December 2026 is closed",
        "The watch rota, widened by Vimes on 2026-11-15",
        "Light the towers on the night of 28 December 2026",
        "Light the first tower by 08:00 on 28 December, then the others",
        "Light the first tower by 28 December 08:00 and the others after it",
        "Light the first tower by 08:00 on 28 December. The others follow",
        "Light one by 08:00 on 26 December, the rest by 08:00 on 28 December",
        "Run the golem trial until 10 January, first report by 09:00 on 30 December",
        "Guard the gate until 5 January; report by 08:00 on 28 December",
        "Rebuild the search. First report by 09:00 SAST on 30 December.",
        "Until 25 December 08:00 SAST no change waits. After that, deploy everything.",
        "Do not open the vault before 09:00 on 25 December 2026",
        "Every letter posted before 09:00 on 25 December 2026 is delivered",
        "The figures from 1 December until 25 December 08:00 are right",
        "Mend the gate by 08:00 on 31 February 2026",
        "Mend the gate by 25:00 on 25 December 2026",
    ] {
        assert_eq!(goal_end(goal, checkpoint), None, "{goal}");
    }
    Ok(())
}
