use std::collections::HashSet;

use super::situation::{Choice, Placed};
use super::snapshot::InjectableLesson;
use crate::state_store::{MemoKind, MemoView, Read};

const SCORES_PER_SESSION: usize = 256;

static SCORES: MemoView<f32> = MemoView::new(MemoKind::LessonScore);
static CHOICES: MemoView<Choice> = MemoView::new(MemoKind::LessonChoice);

pub fn remember_chosen(session: &str, chosen: &[Placed<'_>]) {
    super::assignment::chosen_again(session, chosen.iter().map(|placed| placed.lesson.id));
    for placed in chosen {
        CHOICES.put(session, &placed.lesson.id.to_string(), placed.choice, None);
    }
    let scored: Vec<_> = chosen
        .iter()
        .map(|placed| (placed.lesson, placed.relevance))
        .collect();
    remember_scores(session, &scored);
}

pub fn remember_choice(session: &str, lesson_id: i64, (score, choice): (f32, Choice)) {
    super::assignment::chosen_again(session, [lesson_id]);
    CHOICES.put(session, &lesson_id.to_string(), choice, None);
    SCORES.put(session, &lesson_id.to_string(), score, None);
}

pub fn remember_scores(session: &str, chosen: &[(&InjectableLesson, f32)]) {
    if chosen.is_empty() {
        return;
    }
    for (lesson, score) in chosen {
        SCORES.put(session, &lesson.id.to_string(), *score, None);
    }
    keep_highest(session, chosen);
}

fn keep_highest(session: &str, chosen: &[(&InjectableLesson, f32)]) {
    let Read::Known(Some(mut kept)) = SCORES.entries(session) else {
        return;
    };
    if kept.len() <= SCORES_PER_SESSION {
        return;
    }
    let fresh: HashSet<String> = chosen
        .iter()
        .map(|(lesson, _)| lesson.id.to_string())
        .collect();
    kept.retain(|(lesson, _)| !fresh.contains(lesson));
    kept.sort_by(|a, b| a.1.total_cmp(&b.1));
    let over = (kept.len() + fresh.len()).saturating_sub(SCORES_PER_SESSION);
    for (lesson, _) in kept.into_iter().take(over) {
        SCORES.delete(session, &lesson);
        CHOICES.delete(session, &lesson);
        super::assignment::chosen_again(session, lesson.parse::<i64>());
    }
}

pub fn chosen_choice(session: &str, lesson_id: i64) -> Option<Choice> {
    match CHOICES.get(session, &lesson_id.to_string()) {
        Read::Known(choice) => choice.map(|choice| *choice),
        Read::Unknown => None,
    }
}

pub fn chosen_score(session: &str, lesson_id: i64) -> Option<f64> {
    match SCORES.get(session, &lesson_id.to_string()) {
        Read::Known(score) => score.map(|score| f64::from(*score)),
        Read::Unknown => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lesson_cache::snapshot::LessonRoute;

    fn lesson(id: i64) -> InjectableLesson {
        InjectableLesson {
            id,
            kind: "convention".to_owned(),
            text: format!("lesson {id}"),
            topic: None,
            agent_id: None,
            revision: 1,
            route: LessonRoute::Injection,
            source_session: None,
            audience: None,
            situational: false,
        }
    }

    #[test]
    fn scores_over_the_session_cap_drop_the_lowest_and_keep_the_new() {
        let session = "scores-cap-session";
        let lessons: Vec<InjectableLesson> = (0..300).map(lesson).collect();
        for (i, lesson) in lessons.iter().enumerate() {
            let score = if i == 0 { 0.99 } else { i as f32 / 1_000.0 };
            remember_scores(session, &[(lesson, score)]);
        }
        let kept = SCORES
            .entries(session)
            .known()
            .flatten()
            .unwrap_or_default();
        assert_eq!(kept.len(), SCORES_PER_SESSION);
        assert_eq!(chosen_score(session, 0), Some(f64::from(0.99f32)));
        assert_eq!(chosen_score(session, 1), None);
        assert!(chosen_score(session, 299).is_some());
    }
}
