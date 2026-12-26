use super::super::pick::question_key;
use super::*;
use crate::llm::decisions::Answer;

fn skills(count: usize) -> Vec<Skill> {
    (0..count)
        .map(|n| (format!("skill-{n:02}"), format!("does thing {n}")))
        .collect()
}

fn answered(choices: &[(usize, &str, f64)]) -> Asked {
    Asked::answered(
        choices
            .iter()
            .map(|(message, skill, p)| {
                (
                    question_key(*message),
                    Answer::Choice {
                        choice: (*skill).to_owned(),
                        probabilities: BTreeMap::from([((*skill).to_owned(), *p)]),
                        confidence: None,
                    },
                )
            })
            .collect(),
    )
}

#[test]
fn every_skill_is_offered_once_in_rounds_of_a_bounded_size() {
    for count in [1, 36, 37, 53, 67, 150] {
        let rounds = split(&skills(count));
        assert!(rounds.iter().all(|round| round.len() <= MOST_OFFERED));
        assert_eq!(rounds.concat(), skills(count));
    }
    assert_eq!(split(&skills(36)).len(), 1);
    assert_eq!(split(&skills(67)).len(), 2);
}

#[test]
fn a_message_with_winners_in_two_rounds_is_asked_once_more_between_them() {
    let mut standing = Standing::default();
    standing.add(
        &answered(&[(1, "skill-03", 0.8), (2, "none", 0.9), (3, "skill-04", 0.7)]),
        1..=3,
    );
    standing.add(
        &answered(&[(1, "skill-52", 0.9), (2, "none", 0.9), (3, "none", 0.9)]),
        1..=3,
    );
    assert_eq!(
        standing.undecided(),
        BTreeMap::from([(1, vec!["skill-03".to_owned(), "skill-52".to_owned()])])
    );
    standing.settle(&answered(&[(1, "skill-52", 0.95)]));
    assert_eq!(standing.chosen(1), Some("skill-52"));
    assert_eq!(standing.chosen(2), None);
    assert_eq!(standing.chosen(3), Some("skill-04"));
}

#[test]
fn none_in_the_last_round_leaves_the_message_without_a_skill() {
    let mut standing = Standing::default();
    for skill in ["skill-01", "skill-40"] {
        standing.add(&answered(&[(1, skill, 0.6)]), [1]);
    }
    standing.settle(&answered(&[(1, "none", 0.7)]));
    assert_eq!(standing.chosen(1), None);
    assert!(standing.undecided().is_empty());
}

#[test]
fn a_skill_a_round_is_not_sure_of_does_not_go_on() {
    let mut standing = Standing::default();
    standing.add(&answered(&[(1, "skill-01", 0.45)]), [1]);
    standing.add(&answered(&[(1, "skill-40", 0.6)]), [1]);
    assert!(standing.undecided().is_empty());
    assert_eq!(standing.chosen(1), Some("skill-40"));
}
