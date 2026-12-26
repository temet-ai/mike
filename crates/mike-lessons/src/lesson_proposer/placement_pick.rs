use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::placement::{Home, PlacementAnswer};
use crate::llm::decisions::Question;
use crate::llm::decisions::env::head_chars;
use crate::llm::decisions::point::{Asked, choice, noul};
use crate::store::persistence::project_knowledge::GuidanceRow;

pub const NO_DOCUMENT: &str = "none";
pub const MIN_PERSONA: f64 = 0.5;
pub const HOME_KEY: &str = "home";
pub const COVERED_KEY: &str = "covered_by";
pub const PERSONA_KEY: &str = "persona";
const MAX_DOCUMENTS: usize = 8;
const SUMMARY_CHARS: usize = 300;

pub fn home_from(code: &str) -> Option<Home> {
    match code {
        "rule" => Some(Home::Rule),
        "skill" => Some(Home::Skill),
        "agent" => Some(Home::Agent),
        "memory" => Some(Home::Memory),
        "nowhere" => Some(Home::Nowhere),
        _ => None,
    }
}

const HOMES: &[(&str, &str)] = &[
    (
        "memory",
        "A fact, a warning, a preference or a correction, to be recalled when it matters.",
    ),
    (
        "skill",
        "A procedure with several ordered steps or a checklist for one recognisable job.",
    ),
    (
        "rule",
        "A short constraint that holds for certain files, whose paths it names.",
    ),
    (
        "agent",
        "A description of an agent: who it is, what it owns, how it decides.",
    ),
    ("nowhere", "A shown document already says it."),
];

pub fn documents(shown: &[GuidanceRow]) -> Vec<&GuidanceRow> {
    shown.iter().take(MAX_DOCUMENTS).collect()
}

pub fn placement_questions(shown: &[GuidanceRow]) -> BTreeMap<String, Question> {
    let mut out = BTreeMap::from([
        (
            HOME_KEY.to_owned(),
            choice(
                "Where should this lesson be kept? Most lessons are facts or corrections and belong in memory.",
                HOMES,
            ),
        ),
        (
            PERSONA_KEY.to_owned(),
            noul(
                "Is the lesson about who an agent is, what it owns and how it decides, rather than a how-to, a command, a path or a project fact?",
                "the lesson describes an agent persona",
                "the lesson is a how-to, a command, a path or a project fact",
            ),
        ),
    ]);
    let docs = documents(shown);
    if !docs.is_empty() {
        let mut options: Vec<(&str, &str)> = docs
            .iter()
            .map(|d| (d.relative_path.as_str(), d.title.as_str()))
            .collect();
        options.push((NO_DOCUMENT, "no shown document covers the lesson"));
        out.insert(
            COVERED_KEY.to_owned(),
            choice(
                "Which shown document already covers the lesson, or is the one it belongs in?",
                &options,
            ),
        );
    }
    out
}

fn after_frontmatter(body: &str) -> &str {
    let trimmed = body.trim_start();
    let Some(rest) = trimmed.strip_prefix("---") else {
        return trimmed;
    };
    match rest.find("\n---") {
        Some(end) => rest[end + 4..]
            .trim_start_matches(|c: char| c != '\n')
            .trim_start(),
        None => trimmed,
    }
}

fn summary_of(document: &GuidanceRow) -> String {
    let declared = document
        .metadata
        .get("summary")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match declared {
        Some(summary) => head_chars(summary, SUMMARY_CHARS),
        None => head_chars(after_frontmatter(&document.body).trim(), SUMMARY_CHARS),
    }
}

pub fn document_cards(shown: &[GuidanceRow]) -> Vec<Value> {
    documents(shown)
        .iter()
        .map(|d| {
            json!({
                "path": d.relative_path,
                "kind": d.kind_label(),
                "title": d.title,
                "summary": summary_of(d),
            })
        })
        .collect()
}

pub fn is_a_persona(asked: &Asked) -> Option<bool> {
    asked.noul(PERSONA_KEY).map(|p| p >= MIN_PERSONA)
}

pub fn placement_from(asked: &Asked, shown: &[GuidanceRow]) -> Option<PlacementAnswer> {
    let (home_code, home_p) = asked.choice(HOME_KEY)?;
    let home = home_from(home_code)?;
    let covered = asked
        .choice(COVERED_KEY)
        .filter(|(path, _)| *path != NO_DOCUMENT)
        .filter(|(path, _)| shown.iter().any(|d| d.relative_path == *path))
        .map(|(path, _)| path.to_owned())
        .unwrap_or_default();
    let persona = is_a_persona(asked) == Some(true);
    Some(PlacementAnswer {
        home,
        covered_by: covered,
        reason: format!(
            "The decision model placed the lesson as {home_code} (probability {home_p:.2})"
        ),
        persona,
    })
}
