use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::pick_named::is_named;
use super::resolve_text::{Text, contains_bounded, is_deictic, tokenize};
use super::said::{Said, said};

pub const MIN_SCORE: f64 = 0.3;
const LEAD_MARGIN: f64 = 0.15;
const MAX_SEVERAL: usize = 3;
const RECENT_TURN_LIMIT: usize = 3;

const EXPLICIT_MENTION_WEIGHT: f64 = 1.0;
const LINKED_SESSION_WEIGHT: f64 = 0.6;
const BRANCH_WEIGHT: f64 = 0.6;
const WORKTREE_WEIGHT: f64 = 0.5;
const RECENT_MENTION_WEIGHT: f64 = 0.45;
const CHECKOUT_WEIGHT: f64 = 0.4;
const OWN_LATEST_WEIGHT: f64 = 0.3;

const RECENCY_WEIGHT: f64 = 0.5;
const RECENCY_HALF_LIFE_DAYS: f64 = 3.0;
const RECENCY_FLOOR: f64 = 0.15;
const SECONDS_PER_DAY: f64 = 86_400.0;

const WORD_WEIGHT: f64 = 0.2;
const WORD_COUNT_CAP: usize = 3;
const WORD_OVERLAP_FLOOR: usize = 2;
const MIN_SINGLE_WORD_SLUG_CHARS: usize = 6;
const MIN_SLUG_PHRASE_PARTS: usize = 2;

pub(super) const OPEN_STATUSES: &[&str] = &["active", "implementing", "review", "in-progress"];
const DEFAULT_BRANCHES: &[&str] = &["main", "master"];

pub use crate::lesson_cache::keeper::ThreadFacts;

#[derive(Debug, Clone)]
pub struct SessionFacts<'a> {
    pub session_uuid: Uuid,
    pub cwd: Option<&'a str>,
    pub branch: Option<&'a str>,
    pub recent_turn_text: Vec<&'a str>,
}

#[derive(Debug, Clone)]
pub struct ResolveInput<'a> {
    pub prompt: Option<&'a str>,
    pub session: SessionFacts<'a>,
    pub threads: &'a [ThreadFacts],
    pub now: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    ExplicitMention,
    RecentMention,
    LinkedSession,
    OwnLatest,
    CheckoutMatch,
    SharedCheckout,
    BranchMatch,
    WorktreeMatch,
    RecentCheckpoint,
    PromptWords,
    Deictic,
}

impl Signal {
    fn anchors(self) -> bool {
        !matches!(
            self,
            Self::SharedCheckout | Self::RecentCheckpoint | Self::PromptWords | Self::Deictic
        )
    }

    fn is_session_signal(self) -> bool {
        matches!(
            self,
            Self::LinkedSession | Self::CheckoutMatch | Self::BranchMatch | Self::WorktreeMatch
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub slug: String,
    pub score: f64,
    pub signals: Vec<Signal>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Resolution {
    One(Pick),
    Several(Vec<Pick>),
    None,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    Named,
    Continuation,
    Silent,
    Peer,
}

struct Prompt {
    said: Said,
    text: Text,
}

impl Prompt {
    fn of(input: &ResolveInput<'_>) -> Self {
        let said = input.prompt.map(said).unwrap_or_default();
        Self {
            text: Text::new(&said.text),
            said,
        }
    }

    fn names(&self, thread: &ThreadFacts) -> bool {
        let slug = thread.slug.to_lowercase();
        is_named(&self.said.text, &slug)
            || !self.said.only_by_peers && self.text.mentions(distinctive(&slug), &haystack(thread))
    }

    fn ask(&self) -> Ask {
        match self.said.typed.as_str() {
            "" if self.said.only_by_peers => Ask::Peer,
            "" => Ask::Silent,
            text if is_deictic(text) => Ask::Continuation,
            _ => Ask::Named,
        }
    }
}

struct Context<'a> {
    prompt: &'a Prompt,
    turns: Text,
    prompt_words: BTreeSet<String>,
    session: &'a SessionFacts<'a>,
    checkout_threads: usize,
    own_latest: Option<&'a str>,
    now: DateTime<Utc>,
    ask: Ask,
}

struct Candidate {
    pick: Pick,
    shared_words: usize,
    name_words: usize,
}

impl Candidate {
    fn has(&self, wanted: impl Fn(Signal) -> bool) -> bool {
        self.pick.signals.iter().any(|signal| wanted(*signal))
    }

    fn anchored(&self) -> bool {
        self.has(Signal::anchors) || self.shared_words > 0
    }

    fn qualifies(&self, ask: Ask) -> bool {
        match ask {
            Ask::Named => {
                self.has(|s| s == Signal::ExplicitMention)
                    || self.shared_words >= WORD_OVERLAP_FLOOR
            }
            Ask::Continuation => true,
            Ask::Silent => self.has(|s| s.is_session_signal() || s == Signal::ExplicitMention),
            Ask::Peer => self.has(|s| s == Signal::ExplicitMention),
        }
    }
}

fn open_threads<'a>(input: &'a ResolveInput<'a>, prompt: &Prompt) -> Vec<&'a ThreadFacts> {
    input
        .threads
        .iter()
        .filter(|thread| OPEN_STATUSES.contains(&thread.status.as_str()))
        .filter(|thread| !thread.is_past_its_end(input.now) || prompt.names(thread))
        .collect()
}

pub fn ranked_candidates(input: &ResolveInput<'_>, limit: usize) -> Vec<Pick> {
    let prompt = Prompt::of(input);
    let open = open_threads(input, &prompt);
    let ctx = build_context(input, &prompt, &open);
    let mut picks: Vec<Pick> = open
        .iter()
        .map(|thread| score_thread(thread, &ctx).pick)
        .filter(|pick| pick.score > 0.0)
        .collect();
    picks.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.slug.cmp(&b.slug))
    });
    picks.truncate(limit);
    picks
}

pub fn resolve(input: &ResolveInput<'_>) -> Resolution {
    let prompt = Prompt::of(input);
    let open = open_threads(input, &prompt);
    let ctx = build_context(input, &prompt, &open);
    let mut candidates: Vec<Candidate> = open
        .iter()
        .map(|thread| score_thread(thread, &ctx))
        .filter(|candidate| candidate.pick.score >= MIN_SCORE && candidate.qualifies(ctx.ask))
        .collect();
    candidates.sort_by(|a, b| {
        b.pick
            .score
            .total_cmp(&a.pick.score)
            .then_with(|| a.pick.slug.cmp(&b.pick.slug))
    });
    if ctx.ask == Ask::Continuation {
        keep_on_topic(&mut candidates);
        candidates.retain(Candidate::anchored);
    }
    decide(candidates.into_iter().map(|c| c.pick).collect())
}

fn keep_on_topic(candidates: &mut Vec<Candidate>) {
    let top = candidates.iter().map(|c| c.shared_words).max().unwrap_or(0);
    if top > 0 {
        candidates.retain(|c| c.shared_words == top || c.has(|s| s == Signal::ExplicitMention));
    }
    let top_name = candidates.iter().map(|c| c.name_words).max().unwrap_or(0);
    if top_name > 0 {
        candidates.retain(|c| c.name_words == top_name || c.has(|s| s == Signal::ExplicitMention));
    }
}

fn build_context<'a>(
    input: &'a ResolveInput<'a>,
    prompt: &'a Prompt,
    open: &[&'a ThreadFacts],
) -> Context<'a> {
    let turns = &input.session.recent_turn_text;
    let skip = turns.len().saturating_sub(RECENT_TURN_LIMIT);
    Context {
        prompt,
        turns: Text::new(&turns[skip..].join("\n")),
        prompt_words: tokenize(&prompt.said.typed),
        session: &input.session,
        checkout_threads: open
            .iter()
            .filter(|thread| checkout_matches(thread, &input.session))
            .count(),
        own_latest: open
            .iter()
            .filter(|thread| thread.last_session_uuid == Some(input.session.session_uuid))
            .max_by(|a, b| {
                a.last_checkpoint_at
                    .cmp(&b.last_checkpoint_at)
                    .then_with(|| b.slug.cmp(&a.slug))
            })
            .map(|thread| thread.slug.as_str()),
        now: input.now,
        ask: prompt.ask(),
    }
}

fn decide(ranked: Vec<Pick>) -> Resolution {
    let Some(best) = ranked.first().map(|pick| pick.score) else {
        return Resolution::None;
    };
    let close = ranked
        .iter()
        .take_while(|pick| best - pick.score < LEAD_MARGIN)
        .count();
    if close > MAX_SEVERAL {
        return Resolution::None;
    }
    let mut picks = ranked;
    picks.truncate(close);
    match picks.len() {
        0 => Resolution::None,
        1 => picks.pop().map_or(Resolution::None, Resolution::One),
        _ => Resolution::Several(picks),
    }
}

fn score_thread(thread: &ThreadFacts, ctx: &Context<'_>) -> Candidate {
    let slug = thread.slug.to_lowercase();
    let shared_words = shared_word_count(thread, ctx);
    let words_weight = WORD_WEIGHT * shared_words.min(WORD_COUNT_CAP) as f64;
    let in_checkout = checkout_matches(thread, ctx.session);
    let unique_checkout = ctx.checkout_threads == 1;
    let contributions = [
        (
            Signal::ExplicitMention,
            ctx.prompt.names(thread),
            EXPLICIT_MENTION_WEIGHT,
        ),
        (
            Signal::RecentMention,
            ctx.turns.mentions(distinctive(&slug), &haystack(thread)),
            RECENT_MENTION_WEIGHT,
        ),
        (
            Signal::LinkedSession,
            linked(thread, ctx.session),
            LINKED_SESSION_WEIGHT,
        ),
        (
            Signal::OwnLatest,
            ctx.own_latest == Some(thread.slug.as_str()),
            OWN_LATEST_WEIGHT,
        ),
        (
            Signal::CheckoutMatch,
            in_checkout && unique_checkout,
            CHECKOUT_WEIGHT,
        ),
        (
            Signal::SharedCheckout,
            in_checkout && !unique_checkout,
            CHECKOUT_WEIGHT / ctx.checkout_threads.max(1) as f64,
        ),
        (
            Signal::BranchMatch,
            branch_matches(thread, ctx.session),
            BRANCH_WEIGHT,
        ),
        (
            Signal::WorktreeMatch,
            worktree_matches(thread, ctx.session),
            WORKTREE_WEIGHT,
        ),
        (
            Signal::RecentCheckpoint,
            recency(thread, ctx.now) > 0.0,
            recency(thread, ctx.now),
        ),
        (Signal::PromptWords, shared_words > 0, words_weight),
    ];
    let mut score = 0.0;
    let mut signals = Vec::new();
    for (signal, present, weight) in contributions {
        if present {
            score += weight;
            signals.push(signal);
        }
    }
    if ctx.ask == Ask::Continuation {
        signals.push(Signal::Deictic);
    }
    Candidate {
        pick: Pick {
            slug: thread.slug.clone(),
            score,
            signals,
        },
        shared_words,
        name_words: name_word_count(thread, ctx),
    }
}

fn haystack(thread: &ThreadFacts) -> String {
    format!(
        "{} {} {} {}",
        thread.slug,
        thread.title,
        thread.goal,
        thread.branch.as_deref().unwrap_or("")
    )
    .to_lowercase()
}

fn distinctive(slug: &str) -> &str {
    if slug.contains('-') || slug.chars().count() >= MIN_SINGLE_WORD_SLUG_CHARS {
        slug
    } else {
        ""
    }
}

fn shared_word_count(thread: &ThreadFacts, ctx: &Context<'_>) -> usize {
    let thread_words = tokenize(&format!("{} {} {}", thread.slug, thread.title, thread.goal));
    thread_words.intersection(&ctx.prompt_words).count()
}

fn name_word_count(thread: &ThreadFacts, ctx: &Context<'_>) -> usize {
    let lower = thread.slug.to_lowercase();
    let parts: Vec<&str> = lower.split('-').filter(|part| !part.is_empty()).collect();
    (MIN_SLUG_PHRASE_PARTS..=parts.len())
        .rev()
        .find(|&len| {
            parts
                .windows(len)
                .any(|run| ctx.prompt.text.mentions_phrase(&run.join(" ")))
        })
        .unwrap_or(0)
}

fn linked(thread: &ThreadFacts, session: &SessionFacts<'_>) -> bool {
    thread.is_of(session.session_uuid)
}

fn trimmed(path: &str) -> &str {
    path.trim_end_matches('/')
}

fn checkout_matches(thread: &ThreadFacts, session: &SessionFacts<'_>) -> bool {
    let Some(cwd) = session.cwd.map(trimmed).filter(|cwd| !cwd.is_empty()) else {
        return false;
    };
    thread.checkout_dirs.iter().any(|dir| trimmed(dir) == cwd)
}

fn branch_matches(thread: &ThreadFacts, session: &SessionFacts<'_>) -> bool {
    match (thread.branch.as_deref(), session.branch) {
        (Some(ours), Some(theirs)) => {
            !ours.is_empty() && ours == theirs && !DEFAULT_BRANCHES.contains(&ours)
        }
        _ => false,
    }
}

fn worktree_matches(thread: &ThreadFacts, session: &SessionFacts<'_>) -> bool {
    match (thread.worktree.as_deref(), session.cwd) {
        (Some(tree), Some(cwd)) => {
            let tree = trimmed(tree);
            !tree.is_empty() && contains_bounded(trimmed(cwd), tree)
        }
        _ => false,
    }
}

fn recency(thread: &ThreadFacts, now: DateTime<Utc>) -> f64 {
    let seconds = now
        .signed_duration_since(thread.last_checkpoint_at)
        .num_seconds()
        .max(0);
    let days = seconds as f64 / SECONDS_PER_DAY;
    let weight = RECENCY_WEIGHT * 0.5_f64.powf(days / RECENCY_HALF_LIFE_DAYS);
    if weight >= RECENCY_FLOOR { weight } else { 0.0 }
}

#[cfg(test)]
#[path = "resolve_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "resolve_eval_tests.rs"]
pub mod eval_tests;

#[cfg(test)]
#[path = "resolve_peer_tests.rs"]
mod peer_tests;
