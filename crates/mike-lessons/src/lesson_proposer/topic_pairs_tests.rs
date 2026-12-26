use super::*;
use crate::store::persistence::lessons::topic_merges::NearTopicPair;

fn purpose(topic: &str, lessons: i64, shipped: bool) -> SkillPurpose {
    SkillPurpose {
        project_id: 1,
        topic: topic.to_owned(),
        lessons,
        shipped,
    }
}

fn near(one: &str, other: &str, distance: f64) -> NearTopicPair {
    NearTopicPair {
        project_id: 1,
        one: one.to_owned(),
        other: other.to_owned(),
        distance,
    }
}

fn same(topic: &str, probability: f64) -> Same {
    Same {
        topic: topic.to_owned(),
        probability,
        attempt_id: None,
    }
}

#[test]
fn candidates_include_a_topic_that_is_near_in_meaning_and_shares_no_word() {
    let (writing, limits) = (
        purpose("writing", 16, false),
        purpose("handover-length-limits", 52, false),
    );
    let mut known = Known::default();
    assert!(candidates_for(&known, &[&writing], &limits).is_empty());
    known.near = vec![near("handover-length-limits", "writing", 0.108)];
    let found = candidates_for(&known, &[&writing], &limits);
    assert_eq!(found.len(), 1);
    let planned = merge(&known, &limits, &writing, &same("writing", 0.95));
    assert_eq!((planned.found_by, planned.sure), (MEANING, true));
}

#[test]
fn candidates_leave_out_topics_somebody_kept_apart() {
    let (a, b) = (
        purpose("proxy-deploys", 3, false),
        purpose("proxy-tests", 2, false),
    );
    let mut known = Known::default();
    assert_eq!(candidates_for(&known, &[&a], &b).len(), 1);
    known
        .apart
        .insert((1, "proxy-deploys".to_owned(), "proxy-tests".to_owned()));
    assert!(candidates_for(&known, &[&a], &b).is_empty());
}

#[test]
fn merge_below_the_sure_mark_or_of_two_live_skills_is_only_a_suggestion() {
    let known = Known::default();
    let (a, b) = (
        purpose("deploys", 3, false),
        purpose("deploy steps", 2, false),
    );
    assert!(!merge(&known, &b, &a, &same("deploys", 0.89)).sure);
    assert!(merge(&known, &b, &a, &same("deploys", 0.9)).sure);
    let (live, other) = (
        purpose("deploys", 3, true),
        purpose("deploy steps", 2, true),
    );
    assert!(!merge(&known, &other, &live, &same("deploys", 0.99)).sure);
}

#[test]
fn same_name_ignores_case_spaces_and_dashes_only() {
    let name = |topic: &str| purpose(topic, 1, false);
    assert!(same_name(
        &name("temet-work daemon"),
        &name("Temet-Work-Daemon")
    ));
    assert!(!same_name(&name("deploy"), &name("deploys")));
}

#[test]
fn items_carry_the_pair_and_its_numbers() {
    let (a, b) = (
        purpose("proxy-deploys", 3, false),
        purpose("proxy-tests", 2, true),
    );
    let found = items(&Known::default(), (&b, &Samples::new()), &[&a]);
    assert_eq!(found[0].item_key, "topics:1/proxy-deploys|proxy-tests");
    assert_eq!(found[0].features["both_have_a_skill"], json!(0.0));
    assert!(found[0].features["names_overlap"].as_f64() > Some(0.0));
}
