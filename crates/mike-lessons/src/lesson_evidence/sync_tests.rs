use super::*;
use crate::llm::decisions::learning::example::checked;

fn day(day: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::days(20_000 + day)
}

fn near(topic: &str, distance: f64) -> NearTopic {
    NearTopic {
        lesson_id: 7,
        topic: topic.to_owned(),
        distance,
        lessons: 2,
        example: String::new(),
    }
}

fn authored(topic: &str, near: Vec<NearTopic>) -> AuthoredRow {
    AuthoredRow {
        id: 7,
        revision: 1,
        project_id: 3,
        text: "Deploy with the script.".to_owned(),
        created_at: day(0),
        session_id: Some(5),
        topic: topic.to_owned(),
        writer: "session".to_owned(),
        source: AUTHORED_TOPIC.to_owned(),
        source_version: VERSION,
        source_key: "lesson:7".to_owned(),
        item_key: "lesson:7/rev:1".to_owned(),
        available_at: day(0),
        group_key: "session:5".to_owned(),
        near: Json(near),
    }
}

#[test]
fn an_authored_topic_is_an_example_with_the_numbers_a_live_question_carries() -> anyhow::Result<()>
{
    let row = authored("deploys", vec![near("deploys", 0.1), near("tests", 0.4)]);
    let example = of_authored(&row).ok_or_else(|| anyhow::anyhow!("no example"))?;
    assert_eq!(example.target, "deploys");
    assert_eq!(example.axis, "lesson_*");
    assert_eq!(example.features["opt/deploys/closeness"], json!(0.9));
    assert_eq!(example.features["opt/new/is_new"], json!(1.0));
    let ask = example.ask.unwrap_or_default();
    assert!(ask["questions"]["lesson_7"]["criteria"]["deploys"].is_string());
    assert!(!ask["state"].to_string().contains("_learning"));
    Ok(())
}

#[test]
fn an_authored_topic_nobody_had_used_does_not_say_that_no_other_fits() {
    let row = authored("releases", vec![near("deploys", 0.1)]);
    assert_eq!(of_authored(&row), None);
}

#[test]
fn an_authored_topic_that_was_not_among_the_offered_ones_is_no_example() {
    let mut many: Vec<NearTopic> = (0..30)
        .map(|n| near(&format!("area-{n:02}"), 0.1 + f64::from(n) / 100.0))
        .collect();
    many.push(near("zebra", 0.9));
    assert_eq!(of_authored(&authored("zebra", many)), None);
    assert_eq!(of_authored(&authored("docs/pages", Vec::new())), None);
}

fn declared(newer_text: &str, distance: f64) -> DeclaredRow {
    DeclaredRow {
        newer: 9,
        newer_at: day(2),
        newer_text: newer_text.to_owned(),
        older: 4,
        older_at: day(0),
        older_text: "Deploy by hand.".to_owned(),
        distance,
        older_source: "operator".to_owned(),
        olders: 1,
        session_id: None,
        target: "supersedes".to_owned(),
        writer: "session".to_owned(),
        source: DECLARED_REPLACEMENT.to_owned(),
        source_version: VERSION,
        source_key: "lesson:9/4".to_owned(),
        item_key: "pair:9/4".to_owned(),
        available_at: day(2),
        group_key: "lesson_family:4".to_owned(),
        origins: Json(vec![origin_read("lesson", 9, newer_text)]),
    }
}

#[test]
fn a_declared_replacement_is_an_example_only_where_the_question_would_be_asked() {
    let example = of_declared(&declared("Never deploy by hand.", 0.2));
    assert_eq!(
        example.map(|e| (e.target, e.axis, e.features["one_forbids"].clone())),
        Some(("supersedes".to_owned(), "relation".to_owned(), json!(1.0)))
    );
    let far = declared("Never deploy by hand.", 0.6);
    assert_eq!(of_declared(&far), None, "a far pair is never asked about");
    let named = declared("This replaces lesson 4: use the script.", 0.2);
    assert_eq!(of_declared(&named), None, "the text settles it already");
}

#[test]
fn a_declared_replacement_also_says_how_the_new_lesson_relates_to_the_stored_one()
-> anyhow::Result<()> {
    let example = of_declared_neighbour(&declared("Never deploy by hand.", 0.2))
        .ok_or_else(|| anyhow::anyhow!("an example expected"))?;
    assert_eq!(
        (
            example.point.as_str(),
            example.axis.as_str(),
            example.target.as_str()
        ),
        ("lesson_relate", "relation_*", "update")
    );
    assert_eq!(example.item_key, "lesson:9/rev:1/lesson:4");
    assert_eq!(example.features["stored_by_a_person"], json!(1.0));
    let ask = example.ask.unwrap_or_default();
    let asked: Vec<&String> = ask["questions"]
        .as_object()
        .into_iter()
        .flat_map(|q| q.keys())
        .collect();
    assert_eq!(asked, ["relation_4"], "it says nothing about the home");
    assert_eq!(ask["state"]["stored_lessons"][0]["lesson_id"], 4);
    Ok(())
}

#[test]
fn a_declared_replacement_settles_no_relation_that_mike_would_not_ask_about() {
    let far = declared("Never deploy by hand.", 0.3);
    assert_eq!(
        of_declared_neighbour(&far),
        None,
        "no neighbour at write time"
    );
    let same = declared("Deploy by hand.", 0.0);
    assert_eq!(
        of_declared_neighbour(&same),
        None,
        "the same words need no question"
    );
    let joins_two = DeclaredRow {
        olders: 2,
        ..declared("Never deploy by hand.", 0.2)
    };
    assert_eq!(of_declared_neighbour(&joins_two), None, "it may be a merge");
}

#[test]
fn a_reviewed_item_takes_its_numbers_from_the_decision_it_reviews() {
    let row = DecidedRow {
        point: "lesson_audience".to_owned(),
        variant: "lesson_audience_v1".to_owned(),
        axis: "audience_*".to_owned(),
        question_key: "audience_7".to_owned(),
        item_key: "lesson:7/rev:1".to_owned(),
        group_key: "lesson_family:7".to_owned(),
        session_id: None,
        decided_at: day(0),
        available_at: day(1),
        target: "operator".to_owned(),
        writer: "operator".to_owned(),
        source: OPERATOR_AUDIENCE.to_owned(),
        source_version: VERSION,
        source_key: "filing:7".to_owned(),
        incumbent: Some("any".to_owned()),
        features: json!({ "audience_7": { "chars": 12.0 }, "audience_8": { "chars": 3.0 } }),
    };
    let example = of_decided(&row);
    assert_eq!(
        example.map(|e| (e.features, e.incumbent)),
        Some((json!({ "chars": 12.0 }), Some("any".to_owned())))
    );
    let without = DecidedRow {
        features: json!({}),
        ..row
    };
    assert_eq!(of_decided(&without), None);
}

fn covering(target: &str) -> DecidedRow {
    DecidedRow {
        point: "lesson_relate".to_owned(),
        variant: "lesson_relate_placement_v2".to_owned(),
        axis: "covered_by".to_owned(),
        question_key: "covered_by".to_owned(),
        item_key: "lesson:7/rev:1".to_owned(),
        group_key: "lesson_family:7".to_owned(),
        session_id: None,
        decided_at: day(0),
        available_at: day(1),
        target: target.to_owned(),
        writer: "operator".to_owned(),
        source: BLIND_CHECK.to_owned(),
        source_version: VERSION,
        source_key: "check:3/turn:9".to_owned(),
        incumbent: Some("none".to_owned()),
        features: json!({ "covered_by": {
            "opt/.claude/rules/deploy.md/closeness": 0.8,
            "opt/none/is_none": 1.0,
        } }),
    }
}

#[test]
fn a_blind_check_of_the_covering_document_teaches_the_document_or_none() -> anyhow::Result<()> {
    let found: Vec<NewExample> = [".claude/rules/deploy.md", "none"]
        .into_iter()
        .filter_map(|target| of_decided(&covering(target)))
        .collect();
    let targets: Vec<&str> = found.iter().map(|e| e.target.as_str()).collect();
    assert_eq!(targets, [".claude/rules/deploy.md", "none"]);
    for example in &found {
        checked(std::slice::from_ref(example))?;
    }
    Ok(())
}

#[test]
fn a_reviewed_document_that_was_not_among_the_offered_ones_is_no_example() {
    assert_eq!(of_decided(&covering(".claude/rules/gone.md")), None);
}
