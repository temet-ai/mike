use serde::Serialize;

use crate::decisions_view::detail::PointDetail;

const OTHER: &str = "other";
const LONGEST_CODE: usize = 64;
const LONGEST_NAME: usize = 120;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Code(String);

impl Code {
    pub fn of(text: &str) -> Self {
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
        let is_code = (1..=LONGEST_CODE).contains(&text.len()) && text.chars().all(plain);
        Self(if is_code { text } else { OTHER }.to_owned())
    }

    pub fn answer(text: &str) -> Self {
        let is_number = !text.is_empty() && text.chars().all(|c| c.is_ascii_digit());
        let is_fixed = is_number || matches!(text, "true" | "false" | "none" | "unsure");
        Self(if is_fixed { text } else { OTHER }.to_owned())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Name(String);

impl Name {
    pub fn of(text: &str) -> Self {
        let plain = |c: char| c.is_ascii_alphanumeric() || "._-:/*".contains(c);
        let is_name = (1..=LONGEST_NAME).contains(&text.len())
            && text.chars().all(plain)
            && !text.starts_with(['/', '.'])
            && !text.contains("..");
        Self(if is_name { text } else { OTHER }.to_owned())
    }
}

pub struct Computers<'a>(Vec<&'a str>);

impl<'a> Computers<'a> {
    pub fn in_all(details: &'a [PointDetail]) -> Self {
        let mut names: Vec<&str> = details
            .iter()
            .flat_map(|d| {
                let asked = d.machines.iter().map(|m| m.machine.as_str());
                let learned = d.learned.machines.iter().map(|m| m.machine.as_str());
                let prompts = d.prompt_times.iter().map(|p| p.machine.as_str());
                asked.chain(learned).chain(prompts)
            })
            .collect();
        names.sort_unstable();
        names.dedup();
        Self(names)
    }

    pub fn number(&self, name: &str) -> usize {
        self.0.binary_search(&name).map_or(0, |at| at + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_code_words_identifiers_and_fixed_answers_go_out() {
        let code = |text: &str| Code::of(text).0;
        assert_eq!(code("settled_by_rule"), "settled_by_rule");
        for free in ["", "a private note", "Alice", "why: he said so", "naïve"] {
            assert_eq!(code(free), OTHER, "{free}");
        }
        assert_eq!(code(&"a".repeat(LONGEST_CODE + 1)), OTHER);

        let name = |text: &str| Name::of(text).0;
        assert_eq!(
            name("typesafe/jev-1.14-20261014"),
            "typesafe/jev-1.14-20261014"
        );
        assert_eq!(name("*"), "*");
        for free in [
            "/home/someone/model",
            "../model",
            "a private note",
            "x@example.com",
        ] {
            assert_eq!(name(free), OTHER, "{free}");
        }

        let answer = |text: &str| Code::answer(text).0;
        assert_eq!(
            (answer("true"), answer("3")),
            ("true".to_owned(), "3".to_owned())
        );
        assert_eq!(answer("a_private_topic"), OTHER);
    }
}
