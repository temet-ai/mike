use std::sync::LazyLock;

use chrono::{DateTime, Datelike, Duration, Month, NaiveDate, NaiveTime, Utc};
use regex::{Captures, Regex};

use crate::lesson_cache::keeper::GoalEnd;

const LEAD: &str = r"(?i)\b(?:until|before|by)\s+";
const DATE: &str = r"(?:(?:mon|tues|wednes|thurs|fri|satur|sun)day,?\s+)?(?:(?<iso>\d{4}-\d{2}-\d{2})|(?<day>\d{1,2})(?:st|nd|rd|th)?\s+(?<month>[a-z]+)(?:,?\s+(?<year>20\d{2}))?)";
const TIME: &str = r"(?<time>\d{1,2}:\d{2})(?:\s*(?<zone>utc|gmt|sast))?\b";
const EASTMOST_HOURS: i64 = 14;
const WESTMOST_HOURS: i64 = -12;

static ENDS: LazyLock<[Regex; 2]> = LazyLock::new(|| {
    [
        compile(&format!(r"{LEAD}{DATE},?\s+(?:at\s+)?{TIME}")),
        compile(&format!(r"{LEAD}{TIME},?\s+(?:on\s+)?{DATE}\b")),
    ]
});
static NO_END_AFTER: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?i)\b(?:no|not|never|nothing|don['\x{2019}]t|from)\b|ed\s+$"));

fn compile(source: &str) -> Regex {
    match Regex::new(source) {
        Ok(regex) => regex,
        Err(error) => panic!("invalid pattern `{source}`: {error}"),
    }
}

pub fn goal_end(goal: &str, last_checkpoint: DateTime<Utc>) -> Option<GoalEnd> {
    let mut ends = ENDS.iter().flat_map(|form| form.captures_iter(goal));
    let (found, None) = (ends.next()?, ends.next()) else {
        return None;
    };
    let whole = found.get(0)?;
    let before = &goal[..whole.start()];
    let is_the_end = !before.contains(['.', ';', ':', ','])
        && !NO_END_AFTER.is_match(before)
        && is_all_the_goal_asks(&goal[whole.end()..]);
    is_the_end
        .then(|| read(&found, last_checkpoint.date_naive()))
        .flatten()
}

fn is_all_the_goal_asks(after: &str) -> bool {
    let after = after.to_lowercase();
    let words: Vec<&str> = after
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    words.first().is_none_or(|first| {
        after.trim_start().starts_with(*first)
            && !["and", "or"].contains(first)
            && !words
                .iter()
                .any(|word| ["then", "after", "afterwards"].contains(word))
    })
}

fn read(found: &Captures<'_>, near: NaiveDate) -> Option<GoalEnd> {
    let time = NaiveTime::parse_from_str(&found["time"], "%H:%M").ok()?;
    let local = date(found, near)?.and_time(time).and_utc();
    let zone = found.name("zone").map(|zone| zone.as_str().to_lowercase());
    let (east, west) = match zone.as_deref() {
        Some("sast") => (2, 2),
        Some(_) => (0, 0),
        None => (EASTMOST_HOURS, WESTMOST_HOURS),
    };
    Some(GoalEnd {
        earliest: local - Duration::hours(east),
        latest: local - Duration::hours(west),
    })
}

fn date(found: &Captures<'_>, near: NaiveDate) -> Option<NaiveDate> {
    if let Some(iso) = found.name("iso") {
        return NaiveDate::parse_from_str(iso.as_str(), "%Y-%m-%d").ok();
    }
    let month = found["month"].parse::<Month>().ok()?.number_from_month();
    let day = found["day"].parse().ok()?;
    let years = match found.name("year") {
        Some(year) => {
            let year = year.as_str().parse().ok()?;
            year..=year
        }
        None => near.year() - 1..=near.year() + 1,
    };
    years
        .filter_map(|year| NaiveDate::from_ymd_opt(year, month, day))
        .min_by_key(|date| date.signed_duration_since(near).num_days().abs())
}

#[cfg(test)]
#[path = "goal_end_tests.rs"]
mod goal_end_tests;
