use super::group::APART;
use super::pairs::Pair;
use crate::llm::decisions::likeness::Words;
use crate::repeated_asks::things::{name_other_things, things_named};
use crate::store::persistence::improvement::repeats::{AskKind, PushbackPrompt};

const POINTERS: [&str; 7] = ["it", "that", "this", "them", "those", "these", "again"];
const ENOUGH_WORDS: usize = 4;

fn points_at_something(text: &str) -> bool {
    Words::of(text).len() < ENOUGH_WORDS
        && text
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| POINTERS.contains(&word.to_lowercase().as_str()))
}

fn is_own_ask(prompt: &PushbackPrompt) -> bool {
    !prompt.kind.is_some_and(AskKind::is_one_ask)
}

pub(super) fn are_other_asks(a: &PushbackPrompt, b: &PushbackPrompt) -> bool {
    if !is_own_ask(a) || !is_own_ask(b) {
        return false;
    }
    let same_words_elsewhere =
        a.asked == b.asked && a.project_path != b.project_path && points_at_something(&a.text);
    same_words_elsewhere || name_other_things(&a.text, &b.text)
}

pub(super) fn tell_apart(kept: &[PushbackPrompt], sim: &mut [Vec<f32>]) -> Vec<Pair> {
    let mut apart = Vec::new();
    let pointing: Vec<usize> = (0..kept.len())
        .filter(|&at| is_own_ask(&kept[at]))
        .filter(|&at| {
            points_at_something(&kept[at].text) || !things_named(&kept[at].text).is_empty()
        })
        .collect();
    for (nth, &i) in pointing.iter().enumerate() {
        for &j in &pointing[nth + 1..] {
            if are_other_asks(&kept[i], &kept[j]) {
                apart.push(Pair {
                    i,
                    j,
                    cosine: sim[i][j],
                });
                sim[i][j] = APART;
                sim[j][i] = APART;
            }
        }
    }
    apart
}

#[cfg(test)]
#[path = "told_apart_tests.rs"]
mod tests;
