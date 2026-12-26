use std::collections::{HashMap, HashSet};

use super::group::cosine_matrix;
use super::pairs::Pair;
use super::told_apart::tell_apart;
use crate::store::persistence::improvement::repeats::{AskKind, PushbackPrompt};

const MACHINE_OPENERS: [&str; 8] = [
    "Coordinator wake",
    "coordinator wake",
    "Acceptance seat",
    "acceptance pass:",
    "observer deep cycle",
    "Stop hook feedback:",
    "A session-scoped Stop hook",
    "Output token limit hit",
];

fn is_machine_written(text: &str) -> bool {
    let t = text.trim_start();
    MACHINE_OPENERS.iter().any(|opener| t.starts_with(opener))
}

fn first_of_each_text_per_session(prompts: Vec<PushbackPrompt>) -> Vec<PushbackPrompt> {
    let mut seen = HashSet::new();
    let is_first: Vec<bool> = prompts
        .iter()
        .map(|p| !is_machine_written(&p.text) && seen.insert((p.session_id, p.asked.trim())))
        .collect();
    prompts
        .into_iter()
        .zip(is_first)
        .filter_map(|(prompt, is_first)| is_first.then_some(prompt))
        .collect()
}

pub(super) struct Compared {
    pub(super) said: usize,
    pub(super) kept: Vec<PushbackPrompt>,
    pub(super) sim: Vec<Vec<f32>>,
    pub(super) told_apart: Vec<Pair>,
}

impl Compared {
    pub(super) fn of(prompts: Vec<PushbackPrompt>) -> Self {
        let said = prompts.len();
        let kept = first_of_each_text_per_session(prompts);
        let vectors: Vec<&[f32]> = kept.iter().map(|p| p.embedding.as_slice()).collect();
        let mut sim = cosine_matrix(&vectors);
        forget_likeness_of_goes(&kept, &mut sim);
        same_words_are_the_same(&kept, &mut sim);
        let told_apart = tell_apart(&kept, &mut sim);
        Self {
            said,
            kept,
            sim,
            told_apart,
        }
    }
}

fn forget_likeness_of_goes(kept: &[PushbackPrompt], sim: &mut [Vec<f32>]) {
    let goes = (0..kept.len()).filter(|&i| kept[i].kind == Some(AskKind::Go));
    for i in goes {
        for j in (0..kept.len()).filter(|&j| j != i) {
            sim[i][j] = 0.0;
            sim[j][i] = 0.0;
        }
    }
}

fn same_words_are_the_same(kept: &[PushbackPrompt], sim: &mut [Vec<f32>]) {
    for places in places_of_each_text(kept).values() {
        for (nth, &i) in places.iter().enumerate() {
            for &j in &places[nth + 1..] {
                sim[i][j] = 1.0;
                sim[j][i] = 1.0;
            }
        }
    }
}

pub(super) fn places_of_each_text(kept: &[PushbackPrompt]) -> HashMap<&str, Vec<usize>> {
    let mut places: HashMap<&str, Vec<usize>> = HashMap::new();
    for (at, prompt) in kept.iter().enumerate() {
        places.entry(&prompt.asked).or_default().push(at);
    }
    places
}
