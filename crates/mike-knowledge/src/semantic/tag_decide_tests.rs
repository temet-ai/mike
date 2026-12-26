use super::*;
use crate::llm::decisions::learning::example::options_in;
use crate::llm::decisions::learning::reading::THIS_QUESTION;

fn correction(id: i64) -> CorrectionForTagging {
    CorrectionForTagging {
        item_id: id,
        corrected_turn_id: 1,
        session_uuid: "s".to_owned(),
        request_id: None,
        qualification: "gold".to_owned(),
        qualification_ref: "ref".to_owned(),
        embedding: String::new(),
    }
}

fn anchor(item_id: i64, pattern: &str) -> AnchorHit {
    AnchorHit {
        item_id,
        pattern: pattern.to_owned(),
        origin_session_uuid: None,
        request_id: None,
        similarity: 0.8,
        score: 0.1,
    }
}

fn row(id: i64) -> NewAssignment {
    NewAssignment {
        corrected_turn_id: 1,
        correction_item_id: id,
        qualification: "gold".to_owned(),
        qualification_ref: "ref".to_owned(),
        pattern: None,
        score: 0.0,
        similarity: 0.0,
        anchor_item_id: None,
        runner_up_pattern: None,
        margin: None,
        top_anchors: json!([]),
        floor_id: 1,
        tagger_version: "tagger-v1".to_owned(),
        embedder_key: "k".to_owned(),
    }
}

fn pick(key: &str, p: f64) -> Answer {
    Answer::Choice {
        choice: key.to_owned(),
        probabilities: BTreeMap::from([(key.to_owned(), p)]),
        confidence: None,
    }
}

#[test]
fn compose_known_pattern_is_tagged_and_none_or_unknown_is_not() {
    let corrections = [correction(1), correction(2), correction(3)];
    let units: Vec<Unit<'_>> = corrections
        .iter()
        .map(|c| Unit {
            correction: c,
            text: "fix it".to_owned(),
            done: String::new(),
            anchors: vec![(anchor(10, "wrong-file"), "an example".to_owned())],
        })
        .collect();
    let asked = Asked::answered(BTreeMap::from([
        (question_key(1), pick("wrong-file", 0.9)),
        (question_key(2), pick(NONE_KEY, 0.7)),
        (question_key(3), pick("invented", 0.9)),
    ]));
    assert_eq!(
        compose(&asked, &units),
        vec![(1, Some("wrong-file".to_owned()), 0.9), (2, None, 0.7)]
    );
}

#[test]
fn compose_one_refused_question_keeps_the_answers_of_the_others() {
    let corrections = [correction(1), correction(2)];
    let units: Vec<Unit<'_>> = corrections
        .iter()
        .map(|c| Unit {
            correction: c,
            text: String::new(),
            done: String::new(),
            anchors: vec![(anchor(10, "wrong-file"), String::new())],
        })
        .collect();
    let asked = Asked::answered(BTreeMap::from([
        (question_key(1), Answer::Refusal),
        (question_key(2), pick("wrong-file", 0.9)),
    ]));
    let decided = compose(&asked, &units);
    assert_eq!(decided, vec![(2, Some("wrong-file".to_owned()), 0.9)]);
    assert_eq!(unanswered_in(&units, &decided), vec![1]);
}

#[test]
fn calls_ask_a_correction_alone_after_three_calls_without_an_answer() {
    let corrections: Vec<CorrectionForTagging> = (1..=9).map(correction).collect();
    let tops = vec![vec![anchor(10, "wrong-file")]; 9];
    let earlier = Unanswered::after(&[(7, 2), (8, 3), (9, 5)]);
    let candidates = candidates(&corrections, &tops, &earlier);
    let asked: Vec<Vec<i64>> = calls(&candidates)
        .iter()
        .map(|call| call.iter().map(|c| c.correction.item_id).collect())
        .collect();
    assert_eq!(
        asked,
        vec![vec![1, 2, 3, 4, 5, 6], vec![7], vec![8], vec![9]]
    );
}

#[test]
fn compose_failed_answer_leaves_the_anchor_rows_alone() {
    let c = correction(1);
    let units = vec![Unit {
        correction: &c,
        text: String::new(),
        done: String::new(),
        anchors: vec![(anchor(10, "wrong-file"), String::new())],
    }];
    assert!(compose(&Asked::failed_with("timeout"), &units).is_empty());
}

#[test]
fn apply_sets_the_pattern_and_the_matching_anchor() {
    let c = correction(1);
    let units = vec![Unit {
        correction: &c,
        text: String::new(),
        done: String::new(),
        anchors: vec![
            (anchor(10, "other"), String::new()),
            (anchor(11, "wrong-file"), String::new()),
        ],
    }];
    let mut rows = vec![row(1)];
    apply(
        &mut rows,
        &units,
        &[(1, Some("wrong-file".to_owned()), 0.9)],
    );
    assert_eq!(rows[0].pattern.as_deref(), Some("wrong-file"));
    assert_eq!(rows[0].anchor_item_id, Some(11));
}

#[test]
fn questions_offer_the_anchor_patterns_and_none() -> anyhow::Result<()> {
    let c = correction(4);
    let units = vec![Unit {
        correction: &c,
        text: "t".to_owned(),
        done: String::new(),
        anchors: vec![
            (anchor(10, "a"), String::new()),
            (anchor(11, "a"), String::new()),
            (anchor(12, "b"), String::new()),
        ],
    }];
    let asked = questions(&units);
    let Some(Question::Choice { criteria, .. }) = asked.get("correction_4") else {
        anyhow::bail!("expected a choice question");
    };
    let keys: Vec<&str> = criteria.keys().map(String::as_str).collect();
    assert_eq!(keys, vec!["a", "b", "none"]);
    assert_eq!(state(&units)["corrections"][0]["correction_item_id"], 4);
    Ok(())
}

#[test]
fn questions_define_each_pattern_by_its_own_example_corrections() -> anyhow::Result<()> {
    let c = correction(5);
    let units = vec![Unit {
        correction: &c,
        text: "t".to_owned(),
        done: String::new(),
        anchors: vec![
            (
                anchor(10, "wrong-file"),
                "you edited the wrong file".to_owned(),
            ),
            (
                anchor(11, "stale-build"),
                "that is the old binary".to_owned(),
            ),
            (
                anchor(12, "wrong-file"),
                "not that file, the other one".to_owned(),
            ),
            (anchor(13, "no-text"), String::new()),
        ],
    }];
    let asked = questions(&units);
    let Some(Question::Choice { criteria, .. }) = asked.get("correction_5") else {
        anyhow::bail!("expected a choice question");
    };
    let wrong_file = criteria.get("wrong-file").map(String::as_str).unwrap_or("");
    assert!(wrong_file.contains("you edited the wrong file"));
    assert!(wrong_file.contains("not that file, the other one"));
    assert!(!wrong_file.contains("old binary"));
    let stale = criteria
        .get("stale-build")
        .map(String::as_str)
        .unwrap_or("");
    assert!(stale.contains("that is the old binary"));
    let bare = criteria.get("no-text").map(String::as_str).unwrap_or("");
    assert!(bare.contains("no-text pattern"));
    Ok(())
}

#[test]
fn every_pattern_on_offer_has_its_numbers_so_a_fitted_model_and_a_blind_answer_fit_the_question() {
    let c = correction(1);
    let units = vec![Unit {
        correction: &c,
        text: "not that file".to_owned(),
        done: String::new(),
        anchors: vec![
            (anchor(10, "wrong-file"), "the other file".to_owned()),
            (anchor(11, "too-much-built"), String::new()),
            (anchor(12, ""), "no pattern yet".to_owned()),
        ],
    }];
    let Some(Question::Choice { criteria, .. }) = questions(&units).remove(&question_key(1)) else {
        panic!("expected a choice question");
    };
    let (key, numbers) = numbers(&units).remove(0);
    assert_eq!(key, question_key(1));
    let named = numbers.as_object().cloned().unwrap_or_default();
    assert!(options_in(named.keys()).into_iter().eq(criteria.keys()));
}

#[test]
fn a_tag_is_acted_on_from_the_cut_off_of_the_tagger_and_none_at_any_chance() {
    let said =
        |answer: Answer| effective_tag(&BTreeMap::from([(question_key(12), answer)]), &Value::Null);
    assert_eq!(
        said(pick("wrong-file", 0.51)).as_deref(),
        Some("wrong-file")
    );
    assert_eq!(said(pick("wrong-file", 0.49)).as_deref(), Some(NONE_KEY));
    assert_eq!(said(pick(NONE_KEY, 0.3)).as_deref(), Some(NONE_KEY));
    assert_eq!(said(Answer::Refusal), None);
}

#[test]
fn a_group_of_corrections_is_read_for_the_one_it_was_kept_for() {
    let group = BTreeMap::from([
        (question_key(12), pick("wrong-file", 0.9)),
        (question_key(31), pick("too-much-built", 0.9)),
    ]);
    let ask = json!({ THIS_QUESTION: question_key(31) });
    assert_eq!(
        effective_tag(&group, &ask).as_deref(),
        Some("too-much-built")
    );
    assert_eq!(effective_tag(&group, &json!({})), None);
}

#[test]
fn a_question_names_whose_corrections_it_shows() {
    let item = |id, turn, request, session| {
        let said = ItemText {
            id,
            text: "said".to_owned(),
            session_id: session,
            operator_turn_id: turn,
            request_id: request,
        };
        (id, said)
    };
    let said = Said {
        texts: HashMap::from([
            item(1, Some(40), Some(90), Some(3)),
            item(10, Some(41), None, Some(4)),
            item(11, None, None, Some(5)),
            item(12, Some(99), None, Some(9)),
        ]),
        done: HashMap::new(),
    };
    let c = correction(1);
    let shown = |id| (anchor(id, "wrong-file"), String::new());
    let units = [Unit {
        correction: &c,
        text: String::new(),
        done: String::new(),
        anchors: vec![shown(10), shown(11), shown(13)],
    }];
    let named = said.sources(&units);
    let named: Vec<(&str, &str)> = named.iter().map(|s| (s.kind, s.id.as_str())).collect();
    assert_eq!(
        named,
        [
            ("request", "90"),
            ("session", "5"),
            ("turn", "40"),
            ("turn", "41")
        ]
    );
}
