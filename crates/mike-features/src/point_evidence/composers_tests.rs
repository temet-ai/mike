use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::composers::{SETTLED_BY_RULE, composers};
use crate::llm::decisions::Answer;
use crate::llm::decisions::learning::replay::Composer;

fn acted(point: &str, question: &str, answer: Answer, ask: &Value) -> Option<String> {
    let asks = |axis: &str| axis == question || axis.ends_with('*');
    let composer = composers()
        .into_iter()
        .find(|c| c.point == point && asks(c.axis))?;
    (composer.effective)(&BTreeMap::from([(question.to_owned(), answer)]), ask)
}

fn yes(p: f64) -> Answer {
    Answer::Noul {
        noul: p,
        confidence: None,
    }
}

fn pick(option: &str, p: f64) -> Answer {
    Answer::Choice {
        choice: option.to_owned(),
        probabilities: BTreeMap::from([(option.to_owned(), p)]),
        confidence: None,
    }
}

fn unit(sentence: &str, written_as: &str) -> Value {
    json!({ "state": { "units": { "unit_0": {
        "action_class": "push", "sentence": sentence, "written_as": written_as,
    } } } })
}

#[test]
fn directive_acts_as_the_dossier_does() {
    let act = |sentence, place, answer| {
        acted("directive", "unit_0", answer, &unit(sentence, place)).unwrap_or_default()
    };
    let plain = "Please push it.";
    assert_eq!(act(plain, "own_words", pick("neither", 0.9)), "neither");
    assert_eq!(
        act(plain, "own_words", pick("authorises_now", 0.6)),
        "authorises_now"
    );
    assert_eq!(act(plain, "quoted", pick("authorises_now", 0.9)), "neither");
    for unsure in ["authorises_now", "neither", "forbids"] {
        assert_eq!(act(plain, "own_words", pick(unsure, 0.59)), "", "{unsure}");
        assert_eq!(
            act("Don't push yet.", "own_words", pick(unsure, 0.59)),
            "forbids",
            "{unsure}"
        );
    }
}

#[test]
fn a_nudge_the_words_settle_is_not_the_models() {
    let act = |ask| acted("prod_detect", "only_nudge", yes(0.1), &ask);
    assert_eq!(act(json!({})).as_deref(), Some("false"));
    assert_eq!(
        act(json!({ SETTLED_BY_RULE: true })).as_deref(),
        Some("true")
    );
    assert_eq!(
        act(json!({ SETTLED_BY_RULE: null })).as_deref(),
        Some("false")
    );
}

#[test]
fn yes_and_no_points_use_the_live_cut_off() {
    for (point, question) in [
        ("probe_session", "session_7"),
        ("diagnostic_phrase", "match_0"),
    ] {
        let act = |p| acted(point, question, yes(p), &json!({}));
        assert_eq!(act(0.5).as_deref(), Some("true"), "{point}");
        assert_eq!(act(0.49).as_deref(), Some("false"), "{point}");
    }
}

#[test]
fn an_answer_mike_would_not_use_is_no_action() {
    let act = |option| acted("label_prelabel", "turn_5", pick(option, 0.9), &json!({}));
    assert_eq!(act("corrected").as_deref(), Some("corrected"));
    assert_eq!(act("delighted"), None);
    assert_eq!(
        acted(
            "directive",
            "unit_0",
            Answer::Refusal,
            &unit("push it", "own_words")
        ),
        None
    );
}

fn level(at: &str, p: f64, rest_at: &str) -> Answer {
    let worth = |level: &str| level.parse::<f64>().unwrap_or_default();
    Answer::Score {
        score: worth(at) * p + worth(rest_at) * (1.0 - p),
        probabilities: BTreeMap::from([(at.to_owned(), p), (rest_at.to_owned(), 1.0 - p)]),
        confidence: Some(p),
    }
}

fn judged(question: &str, outcome: Answer, quality: Answer, left_open: &[&str]) -> String {
    let answers = BTreeMap::from([
        ("outcome".to_owned(), outcome),
        ("quality".to_owned(), quality),
    ]);
    let ask = json!({
        "question_key": question,
        "state": { "ledger": { "left_open": left_open } },
    });
    let of_question = |c: &Composer| c.point == "session_judge" && c.axis == question;
    composers()
        .into_iter()
        .find(of_question)
        .and_then(|composer| (composer.effective)(&answers, &ask))
        .unwrap_or_default()
}

#[test]
fn session_judge_reads_the_outcome_as_the_record_keeps_it() {
    let read =
        |option, p, open: &[&str]| judged("outcome", pick(option, p), level("4", 1.0, "0"), open);
    assert_eq!(read("success", 0.51, &[]), "success");
    for (left_to_the_full_judge, p) in [("success", 0.49), ("in_progress", 0.9), ("unknown", 0.9)] {
        assert_eq!(read(left_to_the_full_judge, p, &[]), "");
    }
    let failed = ["the last checks failed"];
    assert_eq!(read("success", 0.9, &failed), "partial");
    let asks = ["it ends on a question to the operator"];
    assert_eq!(read("success", 0.9, &asks), "unknown");
}

#[test]
fn session_judge_reads_quality_as_the_mean_and_not_as_the_likeliest_level() {
    let read = |quality| judged("quality", pick("success", 0.9), quality, &[]);
    assert_eq!(read(level("4", 0.6, "0")), "2");
    assert_eq!(read(level("4", 0.88, "0")), "4");
}

#[test]
fn session_judge_reads_no_quality_without_the_outcome_asked_beside_it() {
    let ask = json!({ "state": { "ledger": { "left_open": [] } } });
    let alone = acted("session_judge", "quality", level("4", 1.0, "0"), &ask);
    assert_eq!(alone, None);
    let of_sessions = composers()
        .into_iter()
        .filter(|c| c.point == "session_judge");
    assert!(of_sessions.map(|c| c.version).eq([2_u32, 2]));
}

#[test]
fn weasel_after_reads_the_word_as_the_cut_review_does() {
    let read = |p| acted("weasel_after", "used_as_weasel", yes(p), &json!({}));
    assert_eq!(read(0.51).as_deref(), Some("true"));
    assert_eq!(read(0.49).as_deref(), Some("false"));
}

#[test]
fn a_composer_reads_the_question_the_ask_names_among_others() {
    let read = |point: &str, axis: &str, answers: [(&str, Answer); 2], ask: Value| {
        let composer = composers()
            .into_iter()
            .find(|c| c.point == point && c.axis == axis)?;
        let answers = answers.map(|(key, answer)| (key.to_owned(), answer));
        (composer.effective)(&BTreeMap::from(answers), &ask)
    };
    let phrases = || [("match_0", yes(0.9)), ("match_3", yes(0.1))];
    let named = |key: &str| json!({ "question_key": key });
    let phrase = |ask| read("diagnostic_phrase", "match_*", phrases(), ask);
    assert_eq!(phrase(named("match_3")).as_deref(), Some("false"));
    assert_eq!(phrase(named("match_0")).as_deref(), Some("true"));
    assert_eq!(phrase(json!({})), None);
    let ask = json!({ "question_key": "unit_2", "state": { "units": { "unit_2": {
        "action_class": "push", "sentence": "Don't push yet.", "written_as": "own_words",
    } } } });
    let units = [
        ("unit_0", pick("authorises_now", 0.9)),
        ("unit_2", pick("forbids", 0.9)),
    ];
    assert_eq!(
        read("directive", "unit_*", units, ask).as_deref(),
        Some("forbids")
    );
}
