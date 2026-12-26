use super::*;

fn near(topic: &str, distance: f64) -> NearTopic {
    NearTopic {
        lesson_id: 1,
        topic: topic.to_owned(),
        distance,
        lessons: 3,
        example: format!("about {topic}"),
    }
}

fn many() -> Vec<String> {
    (0..70).map(|n| format!("topic-{n:02}")).collect()
}

#[test]
fn offers_reach_a_topic_late_in_the_alphabet() {
    let existing = many();
    let close = [near("topic-69", 0.1), near("topic-03", 0.4)];
    let offered = offers(&existing, "some text", &close.iter().collect::<Vec<_>>());
    assert_eq!(offered.len(), OFFERED);
    assert_eq!(offered[0].topic, "topic-69");
    assert_eq!(offered[1].topic, "topic-03");
}

#[test]
fn offers_keep_a_topic_the_text_names_though_no_near_lesson_has_it() {
    let mut existing = many();
    existing.push("worktree-cleanup".to_owned());
    let close: Vec<NearTopic> = (0..20)
        .map(|n| near(&format!("topic-{n:02}"), 0.1 + f64::from(n) / 100.0))
        .collect();
    let offered = offers(
        &existing,
        "Clean up a worktree when its cleanup is due",
        &close.iter().collect::<Vec<_>>(),
    );
    assert_eq!(offered.len(), OFFERED);
    assert!(offered.iter().any(|o| o.topic == "worktree-cleanup"));
}

#[test]
fn offers_without_a_vector_put_the_named_topics_first() {
    let mut existing = many();
    existing.push("zebra-crossings".to_owned());
    let offered = offers(&existing, "zebra crossings are striped", &[]);
    assert_eq!(offered.len(), OFFERED_WITHOUT_A_VECTOR);
    assert_eq!(offered[0].topic, "zebra-crossings");
}

#[test]
fn features_give_every_option_the_same_names_and_new_its_own() {
    let existing = vec!["deploys".to_owned(), "tests".to_owned()];
    let close = [near("tests", 0.2)];
    let offered = offers(&existing, "run it", &close.iter().collect::<Vec<_>>());
    let found = features(&offered, "new");
    assert_eq!(found["opt/tests/closeness"], json!(0.8));
    assert_eq!(found["opt/deploys/closeness"], json!(0.0));
    assert_eq!(found["opt/new/is_new"], json!(1.0));
    assert_eq!(found["opt/new/closest_topic"], json!(0.8));
}
