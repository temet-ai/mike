use super::*;
use crate::llm::decisions::Answer;

fn purpose(topic: &str, lessons: i64) -> SkillPurpose {
    SkillPurpose {
        project_id: 1,
        topic: topic.to_owned(),
        lessons,
        shipped: false,
    }
}

fn noul_answer(p: f64) -> Answer {
    Answer::Noul {
        noul: p,
        confidence: None,
    }
}

#[test]
fn compose_picks_the_most_likely_candidate_above_the_floor() {
    let asked = Asked::answered(BTreeMap::from([
        (question_key(0), noul_answer(0.75)),
        (question_key(1), noul_answer(0.9)),
    ]));
    assert_eq!(compose(&asked, 2), Some(Some((1, 0.9))));
}

#[test]
fn compose_below_the_floor_keeps_the_topics_apart() {
    let asked = Asked::answered(BTreeMap::from([(question_key(0), noul_answer(0.4))]));
    assert_eq!(compose(&asked, 1), Some(None));
}

#[test]
fn compose_failed_answer_falls_back_to_the_word_rule() {
    assert_eq!(compose(&Asked::failed_with("timeout"), 1), None);
}

#[test]
fn applied_for_keep_apart_answer_marks_skipped() {
    assert_eq!(applied_for(Some(None)), "skipped");
    assert_eq!(applied_for(Some(Some((0, 0.9)))), "chosen");
    assert_eq!(applied_for(None), "none");
}

#[test]
fn remembered_verdict_within_a_day_is_reused_and_expires_after() {
    let topic = purpose("remembered-worker-wake-loops", 3);
    let other = purpose("remembered-worker-message-delivery", 2);
    let key = verdict_key(&topic, &[&other]);
    let then = Instant::now();
    let by = Answerer::for_tests("m");
    remember(&by, key.clone(), None, then);
    let soon = then + Duration::from_secs(60);
    assert_eq!(remembered(&by, &key, soon), Some(None));
    let fitted = Answerer::for_tests("m+fit");
    assert_eq!(remembered(&fitted, &key, soon), None);
    assert_eq!(remembered(&by, &key, then + REMEMBER_FOR), None);
    let same = Same {
        topic: other.topic.clone(),
        probability: 0.9,
        attempt_id: None,
    };
    remember(&by, key.clone(), Some(same.clone()), then);
    assert_eq!(remembered(&by, &key, then), Some(Some(same)));
}

#[test]
fn verdict_key_new_candidate_set_asks_again() {
    let topic = purpose("fleet-coordination", 3);
    let a = purpose("fleet-verification", 2);
    let b = purpose("fleet-messaging", 2);
    assert_ne!(verdict_key(&topic, &[&a]), verdict_key(&topic, &[&a, &b]));
}

#[tokio::test]
async fn plan_moves_without_a_decider_equals_the_word_rule() {
    let purposes = vec![
        purpose("deploying proxy", 4),
        purpose("proxy deploying", 2),
        purpose("database migrations", 3),
    ];
    assert_eq!(
        plan_moves(None, &purposes, &Known::default()).await,
        plan_moves_by_words(&purposes, &Known::default().apart)
    );
}

#[test]
fn questions_and_state_name_the_topic_and_each_candidate() {
    let topic = purpose("deploying proxy", 4);
    let other = purpose("proxy deploys", 2);
    let candidates = vec![&other];
    let asked = questions(candidates.len());
    assert!(asked.contains_key("candidate_0"));
    let Some(Question::Noul { instructions, .. }) = asked.get("candidate_0") else {
        panic!("candidate_0 is not a noul");
    };
    assert_eq!(
        instructions,
        "Do `topic.sample_lessons` and `candidates[0].sample_lessons` describe the same area of work?"
    );
    let value = state(&topic, &candidates, &Samples::new());
    assert_eq!(value["candidates"][0]["topic"], "proxy deploys");
}

#[test]
fn card_leaves_out_the_lesson_count_and_the_shipped_flag() {
    let value = state(&purpose("deploying proxy", 4), &[], &Samples::new());
    assert!(value["topic"].get("lessons").is_none());
    assert!(value["topic"].get("has_shipped_skill").is_none());
}

#[test]
fn state_carries_sample_lessons_per_topic() {
    let topic = purpose("deploying proxy", 4);
    let other = purpose("proxy deploys", 2);
    let samples = Samples::from([
        (
            (1, "deploying proxy".to_owned()),
            vec!["Deploy through scripts/start-proxy.sh".to_owned()],
        ),
        ((1, "proxy deploys".to_owned()), Vec::new()),
    ]);
    let value = state(&topic, &[&other], &samples);
    assert_eq!(
        value["topic"]["sample_lessons"][0],
        "Deploy through scripts/start-proxy.sh"
    );
    assert_eq!(value["candidates"][0]["sample_lessons"], json!([]));
}

#[test]
fn first_line_is_the_first_non_empty_line_capped_at_120_chars() {
    assert_eq!(
        first_line("\n  Never nohup the proxy.\nBecause systemd."),
        "Never nohup the proxy."
    );
    assert_eq!(first_line(&"x".repeat(300)).chars().count(), 120);
    assert_eq!(first_line("   "), "");
}

#[test]
fn effects_say_which_candidate_was_merged_and_which_was_only_suggested() {
    let actions = |p: f64, may: bool| -> Vec<String> {
        let pair = |may_merge| Pair {
            key: "topics:1/a|b".to_owned(),
            may_merge,
        };
        let asked = Asked::answered(BTreeMap::from([(question_key(1), noul_answer(p))]));
        effects(&asked, &[pair(true), pair(may)], Some(Some((1, p))), true)
            .into_iter()
            .map(|e| e.action)
            .collect()
    };
    assert_eq!(actions(0.95, true), ["none", "merged"]);
    assert_eq!(actions(0.8, true), ["none", "suggested"]);
    assert_eq!(actions(0.95, false), ["none", "suggested"]);
    assert!(effects(&Asked::default(), &[], None, true).is_empty());
}

#[test]
fn effects_answer_yes_for_the_chosen_topic_and_no_only_below_the_floor() {
    let pairs: Vec<Pair> = ["a|b", "a|c", "a|d", "a|e"]
        .into_iter()
        .map(|names| Pair {
            key: format!("topics:1/{names}"),
            may_merge: true,
        })
        .collect();
    let asked = Asked::answered(BTreeMap::from([
        (question_key(0), noul_answer(0.95)),
        (question_key(1), noul_answer(0.8)),
        (question_key(2), noul_answer(0.1)),
    ]));
    let said = |in_force: bool| -> Vec<Option<Value>> {
        effects(&asked, &pairs, Some(Some((0, 0.95))), in_force)
            .into_iter()
            .map(|e| e.effective)
            .collect()
    };
    assert_eq!(
        said(true),
        [Some(json!(true)), None, Some(json!(false)), None]
    );
    assert_eq!(said(false), [None, None, None, None]);
}

#[test]
fn effective_is_true_only_for_the_one_candidate_that_would_be_taken() {
    let answers = BTreeMap::from([
        (question_key(0), noul_answer(0.75)),
        (question_key(1), noul_answer(0.9)),
        (question_key(2), noul_answer(0.1)),
    ]);
    let read = |index| effective(&answers, &json!({ THIS_QUESTION: question_key(index) }));
    assert_eq!(read(1).as_deref(), Some("true"));
    assert_eq!(read(2).as_deref(), Some("false"));
    assert_eq!(read(0), None, "likely the same, but another one was taken");
    assert_eq!(effective(&answers, &json!({})), None);
}
