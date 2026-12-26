use super::*;
use crate::llm::decisions::Answer;

fn lesson(id: i64) -> UntopicedLesson {
    UntopicedLesson {
        id,
        revision: 1,
        project_id: 7,
        text: format!("lesson text {id}"),
    }
}

fn existing() -> Vec<String> {
    vec![
        "deploying-the-proxy".to_owned(),
        "database-migrations".to_owned(),
    ]
}

fn pick(key: &str, p: f64) -> Answer {
    Answer::Choice {
        choice: key.to_owned(),
        probabilities: BTreeMap::from([(key.to_owned(), p)]),
        confidence: None,
    }
}

#[test]
fn compose_existing_topic_above_the_floor_is_assigned_and_new_is_left_for_the_model() {
    let lessons = [lesson(1), lesson(2), lesson(3)];
    let group = with_offers(&existing(), &lessons, &[]);
    let asked = Asked::answered(BTreeMap::from([
        (question_key(1), pick("database-migrations", 0.9)),
        (question_key(2), pick(NEW_KEY, 0.8)),
    ]));
    let picked = compose(&asked, &group);
    assert_eq!(picked, vec![(1, "database-migrations".to_owned(), 0.9)]);
    let marked = effects(&asked, &group, &picked, true);
    assert_eq!(
        marked.iter().map(|e| e.action.as_str()).collect::<Vec<_>>(),
        ["filed", "none", "none"]
    );
    assert_eq!(
        marked.into_iter().map(|e| e.effective).collect::<Vec<_>>(),
        [
            Some(json!("database-migrations")),
            Some(json!(NEW_KEY)),
            None
        ]
    );
    assert!(
        effects(&asked, &group, &picked, false)
            .iter()
            .all(|e| e.effective.is_none())
    );
}

#[test]
fn compose_unknown_topic_or_low_probability_assigns_nothing() {
    let lessons = [lesson(1), lesson(2)];
    let group = with_offers(&existing(), &lessons, &[]);
    let asked = Asked::answered(BTreeMap::from([
        (question_key(1), pick("invented", 0.95)),
        (question_key(2), pick("database-migrations", 0.3)),
    ]));
    assert!(compose(&asked, &group).is_empty());
}

#[test]
fn compose_failed_answer_assigns_nothing() {
    let lessons = [lesson(1)];
    let group = with_offers(&existing(), &lessons, &[]);
    assert!(compose(&Asked::failed_with("timeout"), &group).is_empty());
}

#[tokio::test]
async fn assign_to_existing_without_a_decider_assigns_nothing() {
    let assigned = assign_to_existing(None, &existing(), &[lesson(1)]).await;
    assert!(assigned.is_empty());
}

#[test]
fn questions_offer_the_near_topics_with_an_example_and_new_for_each_lesson() -> anyhow::Result<()> {
    let lessons = [lesson(3)];
    let near = NearTopic {
        lesson_id: 3,
        topic: "deploying-the-proxy".to_owned(),
        distance: 0.2,
        lessons: 4,
        example: "Never deploy by hand.".to_owned(),
    };
    let group = with_offers(&existing(), &lessons, &[near]);
    let asked = questions(&group);
    let Some(Question::Choice { criteria, .. }) = asked.get("lesson_3") else {
        anyhow::bail!("expected a choice question");
    };
    assert!(criteria.contains_key(NEW_KEY));
    assert_eq!(
        criteria.get("deploying-the-proxy").map(String::as_str),
        Some("lessons about deploying-the-proxy, such as: Never deploy by hand.")
    );
    assert_eq!(state(&group)["lessons"][0]["id"], 3);
    assert_eq!(items(&group)[0].item_key, "lesson:3/rev:1");
    Ok(())
}
