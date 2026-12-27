use std::collections::BTreeMap;

use serde_json::{Value, json};
use uuid::Uuid;

use super::blocked_features::{numbers, screen_key};
use super::blocked_shown::{CONSUMER, Dialog, destination};
use super::blocked_signatures;
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::text::tail_chars;
use crate::llm::decisions::trace::{ByRule, ItemEffect, LEARNING, Trace};
use crate::llm::decisions::{Answer, Question};

pub const POINT: &str = "blocked_dialog";
pub const QUESTION_SET: &str = "blocked_dialog_v1";
pub const WHICH: &str = "which";
pub const UNKNOWN: &str = "unknown";
const SCREEN_CHARS: usize = 1500;

pub const DEVELOPMENT_CHANNELS: &str = "development_channels";
pub const FOLDER_TRUST: &str = "folder_trust";
pub const PERMISSION_PROMPT: &str = "permission_prompt";
pub const MCP_SERVER: &str = "mcp_server_approval";
pub const LOGIN: &str = "login";
pub const FIRST_RUN: &str = "first_run_setup";
pub const BYPASS_WARNING: &str = "bypass_permissions_warning";
pub const SIGNATURE: &str = "signature";
const BY_SIGNATURE: &str = "dialog_signature";

const DIALOGS: &[(&str, &str, &str)] = &[
    (
        DEVELOPMENT_CHANNELS,
        "the development-channels dialog",
        "The screen asks whether to load development channels.",
    ),
    (
        FOLDER_TRUST,
        "the folder trust dialog",
        "The screen asks whether to trust the files in this folder.",
    ),
    (
        PERMISSION_PROMPT,
        "a tool permission prompt",
        "The screen asks whether to allow a tool, command or file edit, with numbered answers.",
    ),
    (
        MCP_SERVER,
        "the MCP server approval dialog",
        "The screen asks whether to use a new MCP server from a project file.",
    ),
    (
        LOGIN,
        "the login dialog",
        "The screen asks the person to sign in or choose a login method.",
    ),
    (
        FIRST_RUN,
        "the first-run setup dialog",
        "The screen shows first-run setup such as choosing a theme or accepting terms.",
    ),
    (
        BYPASS_WARNING,
        "the bypass-permissions warning",
        "The screen warns about running with permission checks bypassed and asks to accept.",
    ),
];

pub(super) fn dialogs() -> &'static [(&'static str, &'static str, &'static str)] {
    DIALOGS
}

pub fn questions() -> BTreeMap<String, Question> {
    let mut options: Vec<(&str, &str)> = DIALOGS
        .iter()
        .map(|(k, _, meaning)| (*k, *meaning))
        .collect();
    options.push((
        UNKNOWN,
        "The screen shows a dialog that is none of these, or no dialog.",
    ));
    BTreeMap::from([(
        WHICH.to_owned(),
        choice(
            "A Claude Code session is blocked on a screen. Which dialog is it?",
            &options,
        ),
    )])
}

pub fn state(screen: &str) -> Value {
    let screen = blocked_signatures::without_secrets(screen);
    let tail = tail_chars(&screen, SCREEN_CHARS);
    json!({"screen_tail": tail, LEARNING: {WHICH: numbers(tail)}})
}

fn pick(asked: &Asked) -> Option<(&'static str, &'static str, f64)> {
    if asked.failed() {
        return None;
    }
    let (picked, probability) = asked.choice(WHICH)?;
    DIALOGS
        .iter()
        .find(|(key, _, _)| *key == picked)
        .map(|(key, name, _)| (*key, *name, probability))
}

pub fn compose(asked: &Asked) -> Option<(&'static str, f64)> {
    pick(asked).map(|(_, name, probability)| (name, probability))
}

pub fn name_of(key: &str) -> Option<&'static str> {
    DIALOGS
        .iter()
        .find(|(known, _, _)| *known == key)
        .map(|(_, name, _)| *name)
}

pub fn effective(answers: &BTreeMap<String, Answer>, _ask: &Value) -> Option<String> {
    let asked = Asked::answered(answers.clone());
    asked.choice(WHICH)?;
    let named = pick(&asked).map_or(UNKNOWN, |(key, _, _)| key);
    Some(named.to_owned())
}

fn shortened(screen: &str) -> Vec<String> {
    let screen = blocked_signatures::without_secrets(screen);
    let is_longer = screen.chars().nth(SCREEN_CHARS).is_some();
    is_longer
        .then(|| format!("the screen before its last {SCREEN_CHARS} characters"))
        .into_iter()
        .collect()
}

fn subject(screen: &str) -> DecisionSubject {
    DecisionSubject {
        trace: Trace {
            subject_key: Some(screen_key(screen)),
            cut: shortened(screen),
            feature_version: Some(blocked_signatures::VERSION.to_owned()),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Named {
    pub key: &'static str,
    pub attempt_id: Option<Uuid>,
}

fn effect_of(named: Option<Named>) -> ItemEffect {
    let action = if named.is_some() { "name" } else { "none" };
    ItemEffect {
        effective: Some(json!(named.map_or(UNKNOWN, |one| one.key))),
        destination: named.and_then(|one| one.attempt_id).map(destination),
        ..ItemEffect::new(WHICH, CONSUMER, action)
    }
}

async fn record_signature(decider: &Decider, screen: &str, key: &'static str) -> Option<Named> {
    let answer = Answer::Choice {
        choice: key.to_owned(),
        probabilities: BTreeMap::from([(key.to_owned(), 1.0)]),
        confidence: None,
    };
    let by = ByRule {
        rule: BY_SIGNATURE,
        answers: BTreeMap::from([(WHICH.to_owned(), answer)]),
    };
    let mut seen = state(&blocked_signatures::without_signatures(screen));
    seen[SIGNATURE] = key.into();
    let asked = decider.settled_by_rule(QUESTION_SET, &seen, &questions(), &subject(screen), by);
    let composed = asked.composed(json!({"score": 1.0}));
    let named = decider.applies().then_some(Named {
        key,
        attempt_id: asked.attempt_id,
    });
    let applied = if named.is_some() { "chosen" } else { "none" };
    decider
        .mark_items(&asked, composed, applied, &[effect_of(named)])
        .await;
    named
}

pub async fn named_key(decider: &Decider, screen: &str, context: Value) -> Option<Named> {
    if let Some(key) = blocked_signatures::find(screen) {
        return record_signature(decider, screen, key).await;
    }
    ask_about(decider, screen, context).await
}

pub(super) async fn ask_about(decider: &Decider, screen: &str, context: Value) -> Option<Named> {
    let asked = decider
        .ask(
            QUESTION_SET,
            state(screen),
            questions(),
            subject(screen),
            context,
        )
        .await;
    let picked = pick(&asked);
    let score = picked.map_or(1.0, |(_, _, p)| p);
    let named = picked
        .filter(|_| decider.applies())
        .map(|(key, _, _)| Named {
            key,
            attempt_id: asked.attempt_id,
        });
    let applied = if named.is_some() { "chosen" } else { "none" };
    let composed = asked.composed(json!({"score": score}));
    decider
        .mark_items(&asked, composed, applied, &[effect_of(named)])
        .await;
    named
}

pub async fn named(decider: &Decider, screen: &str) -> Option<Dialog> {
    let found = named_key(decider, screen, json!({})).await?;
    let name = name_of(found.key)?;
    Some(Dialog::answered_here(
        name,
        found.attempt_id,
        decider.persist(),
    ))
}

pub async fn dialog_via(
    decider: Option<&Decider>,
    serve: Option<&str>,
    screen: &str,
) -> Option<Dialog> {
    let signed = blocked_signatures::find(screen).and_then(name_of);
    let found = match (decider, serve) {
        (Some(decider), _) => named(decider, screen).await,
        (None, _) if signed.is_some() => signed.map(Dialog::read_off),
        (None, Some(base)) => super::blocked_remote::ask(base, screen).await,
        (None, None) => None,
    };
    found.or_else(|| super::blocked::dialog_name(screen).map(Dialog::read_off))
}

pub async fn dialog(decider: Option<&Decider>, inspect_url: &str, screen: &str) -> Option<Dialog> {
    let in_serve = crate::llm::decisions::ambient::installed();
    let serve = (!in_serve).then_some(inspect_url);
    dialog_via(decider, serve, screen).await
}

#[cfg(test)]
#[path = "blocked_jev_tests.rs"]
mod tests;
