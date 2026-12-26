use chrono::{TimeZone, Utc};
use uuid::Uuid;

use super::*;

fn said(turn_id: i64, text: &str, kind: Option<AskKind>) -> PushbackPrompt {
    PushbackPrompt {
        turn_id,
        session_id: Uuid::nil(),
        at: Utc.timestamp_opt(turn_id * 86_400, 0).unwrap(),
        project_path: "/srv/ferry".to_owned(),
        text: text.to_owned(),
        embedding: Vec::new(),
        kind,
        said_before: None,
        answers_turn: None,
        asked: text.to_owned(),
    }
}

fn go(turn_id: i64, said_before: &str) -> PushbackPrompt {
    PushbackPrompt {
        said_before: Some(said_before.to_owned()),
        asked: format!("yes, after {said_before}"),
        ..said(turn_id, "yes", Some(AskKind::Go))
    }
}

fn compared(kept: Vec<PushbackPrompt>, close: &[(usize, usize, f32)]) -> Compared {
    let mut sim = vec![vec![0.0; kept.len()]; kept.len()];
    for &(i, j, cosine) in close {
        sim[i][j] = cosine;
        sim[j][i] = cosine;
    }
    Compared {
        said: kept.len(),
        kept,
        sim,
        told_apart: Vec::new(),
    }
}

fn next(compared: &Compared, answers: &Answers) -> Vec<(usize, usize)> {
    Field::of(compared, answers, 0.84)
        .next_pairs(answers)
        .iter()
        .map(|pair| (pair.i, pair.j))
        .collect()
}

fn answer(answers: &mut Answers, compared: &Compared, (i, j): (usize, usize), same: f64) {
    answers.add(&compared.kept[i].asked, &compared.kept[j].asked, Some(same));
}

#[test]
fn next_pairs_far_below_the_band_start_with_the_closest_and_end_when_all_are_known() {
    let kept = (0..4).map(|n| said(n, &format!("message {n}"), None));
    let compared = compared(
        kept.collect(),
        &[(0, 1, 0.55), (0, 2, 0.7), (1, 2, 0.6), (2, 3, 0.49)],
    );
    let mut answers = Answers::default();

    let first = next(&compared, &answers);
    for pair in [(0, 1), (0, 2), (1, 2)] {
        answer(&mut answers, &compared, pair, 0.1);
    }

    assert_eq!(first, [(0, 2), (1, 2)]);
    assert!(next(&compared, &answers).is_empty());
}

#[test]
fn next_pairs_of_a_group_are_asked_for_its_seed_only() {
    let kept = (0..4).map(|n| said(n, &format!("message {n}"), None));
    let compared = compared(
        kept.collect(),
        &[(0, 1, 0.9), (0, 2, 0.9), (1, 3, 0.7), (0, 3, 0.6)],
    );

    assert_eq!(next(&compared, &Answers::default()), [(0, 3)]);
}

#[test]
fn next_pairs_of_one_kind_need_no_likeness_and_come_before_the_others() {
    let compared = compared(
        vec![
            said(0, "status?", Some(AskKind::Status)),
            said(1, "where are we", Some(AskKind::Status)),
            said(2, "the whole laptop lags", Some(AskKind::SlowMachine)),
            said(3, "I already said the map goes left", Some(AskKind::Again)),
            said(4, "the map goes left", None),
            said(5, "list the boats", None),
            said(6, "show every boat", None),
        ],
        &[(3, 4, 0.6), (5, 6, 0.7)],
    );

    assert_eq!(
        next(&compared, &Answers::default()),
        [(0, 1), (3, 4), (5, 6)]
    );
}

#[test]
fn next_pairs_of_go_aheads_take_the_answers_that_share_the_most_words() {
    let compared = compared(
        vec![
            go(0, "The timetable is ready. Shall I merge the pull request?"),
            go(1, "Which harbour comes first?"),
            go(2, "Checks are green. Shall I merge this pull request?"),
            go(3, "Two harbour names clash. Rename them?"),
            go(4, "May I delete the old charts?"),
        ],
        &[],
    );

    let asked = next(&compared, &Answers::default());

    assert!(asked.contains(&(0, 2)), "{asked:?}");
    assert!(asked.contains(&(1, 3)), "{asked:?}");
}

fn cosine_of(asks: &[usize]) -> Vec<(usize, usize, f32)> {
    (0..asks.len())
        .flat_map(|j| (0..j).map(move |i| (i, j)))
        .map(|(i, j)| (i, j, if asks[i] == asks[j] { 0.65 } else { 0.4 }))
        .collect()
}

#[test]
fn next_pairs_of_one_kind_find_every_ask_in_it_and_not_the_newest_only() {
    let asks: Vec<usize> = (0..15).map(|n| n % 5).chain([5, 6, 7]).collect();
    let kept = (0..asks.len())
        .map(|n| said(n as i64, &format!("message {n}"), Some(AskKind::Status)))
        .collect();
    let mut compared = compared(kept, &cosine_of(&asks));
    let mut answers = Answers::default();

    for _ in 0..asks.len() {
        for (i, j) in next(&compared, &answers) {
            let same = if asks[i] == asks[j] { 0.9 } else { 0.1 };
            answer(&mut answers, &compared, (i, j), same);
        }
    }
    let left_over = next(&compared, &answers);
    answers.write_into(&compared.kept, &mut compared.sim, 0.84);

    let sizes: Vec<usize> = star_groups(&compared.sim, 0.84)
        .iter()
        .map(Vec::len)
        .collect();
    assert_eq!(sizes, [3; 5]);
    assert_eq!(left_over, []);
}

#[test]
fn next_pairs_never_put_a_text_beside_itself() {
    let kept = (0..3).map(|n| said(n, "status?", Some(AskKind::Status)));
    let compared = compared(kept.collect(), &[]);

    assert!(next(&compared, &Answers::default()).is_empty());
}
