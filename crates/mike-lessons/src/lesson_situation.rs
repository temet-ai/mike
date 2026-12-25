pub const MET_AT: f64 = 0.5;
pub const COMES_UP_AT: f64 = 0.35;

const OPENINGS: [&str; 31] = [
    "when",
    "whenever",
    "where",
    "wherever",
    "before",
    "after",
    "while",
    "if",
    "once",
    "during",
    "until",
    "unless",
    "upon",
    "as",
    "given",
    "under",
    "with",
    "within",
    "without",
    "inside",
    "outside",
    "for",
    "to",
    "on",
    "in",
    "at",
    "from",
    "by",
    "any time",
    "every time",
    "each time",
];
const PLACES: [&str; 3] = ["in ", "on ", "for "];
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

pub struct Asked {
    who: &'static str,
    meets: &'static str,
    misses: &'static str,
    rule: &'static str,
}

pub const AFTERWARDS: Asked = Asked {
    who: "The turn",
    meets: "did, or set out to do,",
    misses: "never came near",
    rule: "memory",
};

pub const BEFORE_GIVING: Asked = Asked {
    who: "The task",
    meets: "does, or sets out to do,",
    misses: "never comes near",
    rule: "lesson",
};

impl Asked {
    pub fn met(&self) -> String {
        format!("{} {} {}.", self.who, self.meets, self.governed())
    }

    pub fn not_met(&self) -> String {
        format!("{} {} {}.", self.who, self.misses, self.governed())
    }

    fn governed(&self) -> String {
        format!("the action, file or decision the {} governs", self.rule)
    }
}

pub fn has_situation(text: &str, project_name: &str, by_review: bool) -> bool {
    by_review || opens_with_situation(&without_own_project(text, project_name))
}

pub fn last_part(project_path: &str) -> &str {
    project_path.rsplit('/').next().unwrap_or(project_path)
}

fn without_own_project(text: &str, project_name: &str) -> String {
    let text = text.trim().to_lowercase();
    let project = project_name.trim().to_lowercase();
    if project.is_empty() {
        return text;
    }
    PLACES
        .iter()
        .find_map(|place| {
            let rest = text.strip_prefix(place)?.strip_prefix(&project)?;
            rest.strip_prefix(',')
        })
        .map(|rest| rest.trim_start().to_owned())
        .unwrap_or(text)
}

fn opens_with_situation(text: &str) -> bool {
    opening(text).map_or_else(|| is_named_activity(text), |rest| !starts_with_date(rest))
}

fn opening(text: &str) -> Option<&str> {
    OPENINGS.iter().find_map(|words| {
        let rest = text.strip_prefix(words)?;
        rest.starts_with(char::is_whitespace)
            .then(|| rest.trim_start())
    })
}

fn is_named_activity(text: &str) -> bool {
    let first = text.split_whitespace().next().unwrap_or_default();
    let sentence = text.split(". ").next().unwrap_or(text);
    first.trim_end_matches(':').ends_with("ing") && sentence.contains(": ")
}

fn starts_with_date(text: &str) -> bool {
    let text = text.strip_prefix("of ").unwrap_or(text);
    let mut words = text
        .split_whitespace()
        .map(|word| word.trim_end_matches([',', '.', ':', ';']));
    let first = words.next().unwrap_or_default();
    let second = words.next().unwrap_or_default();
    is_iso_day(first)
        || is_year(first)
        || (is_day(first) && is_month(second))
        || (is_month(first) && (is_day(second) || is_year(second)))
}

fn is_number(word: &str) -> bool {
    !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_year(word: &str) -> bool {
    word.len() == 4 && is_number(word) && word.starts_with("20")
}

fn is_day(word: &str) -> bool {
    let number = ["st", "nd", "rd", "th"]
        .iter()
        .find_map(|ending| word.strip_suffix(ending))
        .unwrap_or(word);
    number.len() <= 2 && is_number(number)
}

fn is_month(word: &str) -> bool {
    word.len() >= 3 && MONTHS.iter().any(|month| month.starts_with(word))
}

fn is_iso_day(word: &str) -> bool {
    let parts: Vec<&str> = word.split('-').collect();
    matches!(parts[..], [year, month, day] if is_year(year) && is_day(month) && is_day(day))
}

#[cfg(test)]
#[path = "lesson_situation_tests.rs"]
mod tests;
