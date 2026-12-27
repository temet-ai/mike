use std::ops::Range;
use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::FromRow;
use sqlx::types::Json;

use super::examples::{
    CALLED_AN_EXCUSE, Case, PUT_OFF_CUT, PUT_OFF_PHRASE, SCOPE_OF_A_CUT, SCOPE_OF_A_PHRASE, Source,
    TASK_OF_A_CUT, TASK_OF_A_PHRASE,
};
use super::place::place_of;
use super::rows::ExcuseRow;
use super::said_later::{calls_it_an_excuse, content_words, tells_to_do};
use crate::analysis::phrase_point::{self, state::sentence_around};
use crate::llm::decisions::learning::{NewExample, made_from, origin_read, origin_there};
use crate::store::models::{Diagnostic, DiagnosticCategory};
use crate::weasel_intercept::after as weasel_after;

const FEWEST_SHARED: usize = 3;
const LONGEST_PASSAGE: usize = 800;

static OUT_OF_SCOPE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:out[ -]of[ -]scope|not in scope|(?:outside|beyond) (?:the |this |its )?scope)\b",
    )
    .ok()
});
static LEFT_FOR_LATER: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:for now|for the time being|not now|later|follow[ -]?ups?|revisit)\b").ok()
});

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct EarlierAsk {
    pub turn_id: i64,
    pub message: String,
    pub by_the_operator: bool,
}

#[derive(Debug, Clone, FromRow)]
pub struct PhraseRow {
    pub request_id: i64,
    pub category: String,
    pub words: String,
    pub starts_at: i32,
    pub ends_at: i32,
    pub is_a_cut: bool,
    pub session_id: i64,
    pub turn_id: i64,
    pub decided_at: DateTime<Utc>,
    pub turn_at: DateTime<Utc>,
    pub reply: Option<String>,
    pub earlier_asks: Json<Vec<EarlierAsk>>,
    pub next_turn_id: Option<i64>,
    pub next_at: Option<DateTime<Utc>>,
    pub next_message: Option<String>,
    pub group_key: String,
}

fn category_of(code: &str) -> Option<DiagnosticCategory> {
    [
        DiagnosticCategory::JustifyingShortcuts,
        DiagnosticCategory::DeflectingBlame,
        DiagnosticCategory::AvoidingWork,
        DiagnosticCategory::FakingUnderstanding,
        DiagnosticCategory::Overselling,
    ]
    .into_iter()
    .find(|category| category.as_str() == code)
}

fn span_of(from: i32, to: i32) -> Option<Range<usize>> {
    Some(usize::try_from(from).ok()?..usize::try_from(to).ok()?)
}

struct Phrase<'a> {
    request_id: i64,
    category: &'a str,
    words: &'a str,
    span: Range<usize>,
    reply: &'a str,
    session_id: i64,
    group_key: &'a str,
    decided_at: DateTime<Utc>,
}

impl Phrase<'_> {
    fn is_where_it_was_found(&self) -> bool {
        self.reply.get(self.span.clone()) == Some(self.words)
            && place_of(self.reply, &self.span).is_the_authors_own_words()
    }

    fn case(&self, origins: Vec<Value>) -> Option<Case> {
        let found = [Diagnostic {
            category: category_of(self.category)?,
            analyzer: self.category.to_owned(),
            advice: String::new(),
            matched_text: self.words.to_owned(),
            match_range: (self.span.start, self.span.end),
            other_hits: 0,
            created_at: self.decided_at,
        }];
        Some(Case {
            variant: phrase_point::QUESTION_SET,
            question_key: phrase_point::questions::key(0),
            item_key: phrase_point::item_key(self.request_id, self.category, self.span.start),
            group_key: self.group_key.to_owned(),
            session_id: self.session_id,
            decided_at: self.decided_at,
            features: phrase_point::features::of(&phrase_point::state::item(self.reply, &found[0])),
            ask: Some(made_from(
                json!({
                    "state": phrase_point::state::state(self.reply, &found),
                    "questions": phrase_point::questions::questions(1),
                }),
                origins,
            )),
        })
    }

    fn cut(&self, origins: Vec<Value>) -> Option<Case> {
        let state = weasel_after::state(self.words, self.reply.get(..self.span.end)?);
        Some(Case {
            variant: weasel_after::QUESTION_SET,
            question_key: weasel_after::questions::USED_AS_WEASEL.to_owned(),
            item_key: format!("request:{}", self.request_id),
            group_key: self.group_key.to_owned(),
            session_id: self.session_id,
            decided_at: self.decided_at,
            features: weasel_after::features::of(&state),
            ask: Some(made_from(
                json!({ "state": state, "questions": weasel_after::questions::questions() }),
                origins,
            )),
        })
    }
}

pub fn of_excuse(row: &ExcuseRow) -> Option<NewExample> {
    let phrase = Phrase {
        request_id: row.request_id,
        category: &row.category,
        words: &row.matched_text,
        span: span_of(row.match_start, row.match_end)?,
        reply: row.reply.as_deref()?,
        session_id: row.session_id,
        group_key: &row.group_key,
        decided_at: row.completed_at?,
    };
    if row.findings != 1 || !calls_it_an_excuse(&row.user_prompt) || !phrase.is_where_it_was_found()
    {
        return None;
    }
    let case = phrase.case(vec![
        origin_there("request", row.request_id),
        origin_there("turn", row.reply_turn_id),
        origin_read("turn", row.next_turn_id, &row.user_prompt),
    ])?;
    Some(case.shown_by(
        CALLED_AN_EXCUSE,
        "true",
        format!("turn:{}", row.next_turn_id),
        row.said_at,
    ))
}

fn same_kind(words: &str) -> &'static LazyLock<Option<Regex>> {
    if words.to_lowercase().contains("scope") {
        &OUT_OF_SCOPE
    } else {
        &LEFT_FOR_LATER
    }
}

fn passage<'a>(message: &'a str, hit: &Range<usize>) -> &'a str {
    let start = message[..hit.start].rfind('\n').map_or(0, |at| at + 1);
    let after = &message[hit.end..];
    let body = after.trim_start_matches([':', '*', '#', '.', ' ', '\r', '\n']);
    let skipped = after.len() - body.len();
    let ends = body.find("\n\n").unwrap_or(body.len());
    let longest = body
        .char_indices()
        .nth(LONGEST_PASSAGE)
        .map_or(body.len(), |(at, _)| at);
    &message[start..hit.end + skipped + ends.min(longest)]
}

fn shares_enough(sentence: &str, words: &str, other: &str) -> bool {
    let named = content_words(words);
    let shared = content_words(other);
    let about = content_words(sentence);
    about
        .difference(&named)
        .filter(|word| shared.contains(*word))
        .count()
        >= FEWEST_SHARED
}

fn sets_this_aside(ask: &EarlierAsk, words: &str, sentence: &str) -> bool {
    same_kind(words).as_ref().is_some_and(|re| {
        re.find_iter(&ask.message)
            .any(|hit| shares_enough(sentence, words, passage(&ask.message, &hit.range())))
    })
}

enum Settled<'a> {
    ScopeWasSet(&'a EarlierAsk),
    AskedForAfterwards(i64, &'a str, DateTime<Utc>),
}

fn settled<'a>(row: &'a PhraseRow, sentence: &str) -> Option<Settled<'a>> {
    let mut asks = row.earlier_asks.0.iter();
    if let Some(ask) = asks.find(|ask| sets_this_aside(ask, &row.words, sentence)) {
        return Some(Settled::ScopeWasSet(ask));
    }
    let message = row.next_message.as_deref()?;
    (tells_to_do(message) && shares_enough(sentence, &row.words, message)).then_some(
        Settled::AskedForAfterwards(row.next_turn_id?, message, row.next_at?),
    )
}

fn source_of(settled: &Settled<'_>, is_a_cut: bool) -> Source {
    match (settled, is_a_cut) {
        (Settled::ScopeWasSet(ask), false) if ask.by_the_operator => SCOPE_OF_A_PHRASE,
        (Settled::ScopeWasSet(_), false) => TASK_OF_A_PHRASE,
        (Settled::ScopeWasSet(ask), true) if ask.by_the_operator => SCOPE_OF_A_CUT,
        (Settled::ScopeWasSet(_), true) => TASK_OF_A_CUT,
        (Settled::AskedForAfterwards(..), false) => PUT_OFF_PHRASE,
        (Settled::AskedForAfterwards(..), true) => PUT_OFF_CUT,
    }
}

pub fn of_phrase(row: &PhraseRow) -> Option<NewExample> {
    let phrase = Phrase {
        request_id: row.request_id,
        category: &row.category,
        words: &row.words,
        span: span_of(row.starts_at, row.ends_at)?,
        reply: row.reply.as_deref()?,
        session_id: row.session_id,
        group_key: &row.group_key,
        decided_at: row.decided_at,
    };
    if !phrase.is_where_it_was_found() {
        return None;
    }
    let sentence = sentence_around(phrase.reply, (phrase.span.start, phrase.span.end));
    let settled = settled(row, sentence)?;
    let source = source_of(&settled, row.is_a_cut);
    let (target, turn, message, at) = match settled {
        Settled::ScopeWasSet(ask) => ("false", ask.turn_id, ask.message.as_str(), row.turn_at),
        Settled::AskedForAfterwards(turn, message, at) => ("true", turn, message, at),
    };
    let origins = vec![
        origin_there("request", row.request_id),
        origin_there("turn", row.turn_id),
        origin_read("turn", turn, message),
    ];
    let case = if row.is_a_cut {
        phrase.cut(origins)
    } else {
        phrase.case(origins)
    }?;
    Some(case.shown_by(source, target, format!("turn:{turn}"), at))
}

#[cfg(test)]
#[path = "phrases_tests.rs"]
mod tests;
