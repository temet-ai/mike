use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, Utc};

const END_LEADS: [&str; 3] = ["until", "before", "by"];
const LINKS: [&str; 4] = ["on", "at", "of", "end"];
const WEEKDAYS: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];
const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];
const ZONES: [(&str, i64); 6] = [
    ("utc", 0),
    ("gmt", 0),
    ("bst", 1),
    ("cet", 1),
    ("cest", 2),
    ("sast", 2),
];
const LATEST_ZONE_HOURS: i64 = -12;
const NOT_THE_END: [&str; 14] = [
    "no",
    "not",
    "never",
    "nothing",
    "nobody",
    "none",
    "without",
    "don't",
    "don\u{2019}t",
    "cannot",
    "from",
    "since",
    "between",
    "or",
];
const PICKS_OUT_ITEMS: [&str; 20] = [
    "day",
    "days",
    "week",
    "weeks",
    "night",
    "hour",
    "hours",
    "anything",
    "everything",
    "those",
    "that",
    "open",
    "older",
    "written",
    "made",
    "built",
    "sent",
    "found",
    "seen",
    "done",
];

struct Word {
    text: String,
    ends_sentence: bool,
}

struct Day {
    year: Option<i32>,
    month: u32,
    day: u32,
}

#[derive(Default)]
struct Moment {
    day: Option<Day>,
    time: Option<NaiveTime>,
    zone_hours: Option<i64>,
}

pub fn goal_end(goal: &str, last_checkpoint: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let words = words(goal);
    words
        .iter()
        .enumerate()
        .filter(|(at, word)| {
            END_LEADS.contains(&word.text.as_str()) && speaks_of_the_goal(&words[..*at])
        })
        .filter_map(|(at, _)| read(&words[at + 1..]).moment(last_checkpoint))
        .max()
}

fn words(goal: &str) -> Vec<Word> {
    goal.split_whitespace()
        .map(|raw| Word {
            text: raw
                .trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase(),
            ends_sentence: raw
                .trim_end_matches(['"', '\'', ')', '\u{201d}', '\u{2019}'])
                .ends_with(['.', ';', ':', '!', '?']),
        })
        .collect()
}

fn speaks_of_the_goal(before: &[Word]) -> bool {
    let mut sentence = before.iter().rev().take_while(|word| !word.ends_sentence);
    let picks_out_items =
        |word: &Word| word.text.ends_with("ed") || PICKS_OUT_ITEMS.contains(&word.text.as_str());
    let denies = |word: &Word| NOT_THE_END.contains(&word.text.as_str());
    sentence
        .next()
        .is_none_or(|word| !picks_out_items(word) && !denies(word))
        && !sentence.any(denies)
}

fn read(words: &[Word]) -> Moment {
    let mut moment = Moment::default();
    let mut at = 0;
    while let Some(used) = moment.take(&words[at..]) {
        at += used;
        if words[at - 1].ends_sentence {
            break;
        }
    }
    moment
}

impl Moment {
    fn take(&mut self, words: &[Word]) -> Option<usize> {
        let first = words.first()?.text.as_str();
        if self.day.is_none()
            && let Some((day, used)) = day(words)
        {
            self.day = Some(day);
            return Some(used);
        }
        if self.time.is_none()
            && let Ok(time) = NaiveTime::parse_from_str(first, "%H:%M")
        {
            self.time = Some(time);
            return Some(1);
        }
        if self.zone_hours.is_none()
            && let Some((_, hours)) = ZONES.iter().find(|(name, _)| *name == first)
        {
            self.zone_hours = Some(*hours);
            return Some(1);
        }
        if first == "the" && words.get(1).is_some_and(|word| word.text == "end") {
            return Some(2);
        }
        (LINKS.contains(&first) || WEEKDAYS.contains(&first)).then_some(1)
    }

    fn moment(&self, near: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let date = self.day.as_ref()?.nearest(near.date_naive())?;
        let local = match self.time {
            Some(time) => date.and_time(time),
            None => date.succ_opt()?.and_time(NaiveTime::MIN),
        };
        let zone = Duration::hours(self.zone_hours.unwrap_or(LATEST_ZONE_HOURS));
        Some(local.checked_sub_signed(zone)?.and_utc())
    }
}

impl Day {
    fn nearest(&self, near: NaiveDate) -> Option<NaiveDate> {
        let in_year = |year| NaiveDate::from_ymd_opt(year, self.month, self.day);
        match self.year {
            Some(year) => in_year(year),
            None => (near.year() - 1..=near.year() + 1)
                .filter_map(in_year)
                .min_by_key(|date| date.signed_duration_since(near).num_days().abs()),
        }
    }
}

fn day(words: &[Word]) -> Option<(Day, usize)> {
    let first = words.first()?;
    if let Ok(date) = NaiveDate::parse_from_str(&first.text, "%Y-%m-%d") {
        let day = Day {
            year: Some(date.year()),
            month: date.month(),
            day: date.day(),
        };
        return Some((day, 1));
    }
    let second = words.get(1)?;
    let (month, day) = month(&second.text)
        .zip(day_of_month(&first.text))
        .or_else(|| month(&first.text).zip(day_of_month(&second.text)))?;
    let year = words
        .get(2)
        .filter(|_| !second.ends_sentence)
        .and_then(|word| year(&word.text));
    let used = if year.is_some() { 3 } else { 2 };
    Some((Day { year, month, day }, used))
}

fn day_of_month(word: &str) -> Option<u32> {
    let digits = ["st", "nd", "rd", "th"]
        .iter()
        .find_map(|suffix| word.strip_suffix(*suffix))
        .unwrap_or(word);
    digits
        .parse()
        .ok()
        .filter(|day| digits.len() <= 2 && (1..=31).contains(day))
}

fn month(word: &str) -> Option<u32> {
    (1..)
        .zip(MONTHS)
        .find(|(_, name)| {
            word == *name || word == "sept" && *name == "september" || word == &name[..3]
        })
        .map(|(number, _)| number)
}

fn year(word: &str) -> Option<i32> {
    word.parse()
        .ok()
        .filter(|year| word.len() == 4 && (2000..2100).contains(year))
}

#[cfg(test)]
#[path = "goal_end_tests.rs"]
mod goal_end_tests;
