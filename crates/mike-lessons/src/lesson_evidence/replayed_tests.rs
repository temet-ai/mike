use serde_json::json;
use sqlx::types::Json;

use super::*;
use crate::llm::decisions::learning::cutoffs::Cutoffs;
use crate::store::persistence::test_support::TestDb;

const YES_OR_NO: [&str; 2] = ["true", "false"];

struct Case {
    key: &'static str,
    options: Vec<&'static str>,
    beside: Vec<(&'static str, Answer)>,
    ask: Value,
}

fn noul(p: f64) -> Answer {
    Answer::Noul {
        noul: p,
        confidence: None,
    }
}

fn picked(option: &str, p: f64) -> Answer {
    Answer::Choice {
        choice: option.to_owned(),
        probabilities: BTreeMap::from([(option.to_owned(), p)]),
        confidence: None,
    }
}

fn case(key: &'static str, options: &[&'static str], ask: Value) -> Case {
    Case {
        key,
        options: options.to_vec(),
        beside: Vec::new(),
        ask,
    }
}

fn covered_by(path: &str) -> Value {
    json!({ "questions": { "covered_by": { "criteria": { path: "", "none": "" } } } })
}

fn compared(rule: &str, stored: &str) -> Value {
    json!({ "state": {
        "new_lesson": rule,
        "stored_lessons": [{ "lesson_id": 4, "text": stored }],
    } })
}

fn cases(point: &str, axis: &str) -> Vec<Case> {
    match (point, axis) {
        ("topic_assign", "lesson_*") => {
            let ask = json!({ "questions": { "lesson_7": { "criteria": { "deploys": "", "new": "" } } } });
            vec![case("lesson_7", &["deploys", NEW_KEY], ask)]
        }
        ("lesson_relation", "relation") => {
            vec![case(
                "relation",
                &["supersedes", "refines", UNRELATED],
                json!({}),
            )]
        }
        ("lesson_relation", "cites") => vec![case("cites", &YES_OR_NO, json!({}))],
        ("lesson_shape", "lesson_*") => vec![case("lesson_7", &YES_OR_NO, json!({}))],
        ("lesson_audience", "audience_*") => {
            vec![case("audience_7", &["operator", "any"], json!({}))]
        }
        ("recall_topic", "typed_*") => {
            let ask = json!({ "state": { "catalog_topics": ["deploys"] } });
            vec![case("typed_0", &["deploys", recall::NONE_KEY], ask)]
        }
        ("lesson_relate", "relation_*") => {
            let all = ["store", "skip", "update", "merge", "contradicts"];
            vec![case("relation_4", &all, compared("Run it.", "Run it."))]
        }
        ("lesson_relate", "home") => vec![
            Case {
                beside: vec![(PERSONA_KEY, noul(1.0))],
                ..case("home", &["memory", "skill", "rule", "agent"], json!({}))
            },
            Case {
                beside: vec![(COVERED_KEY, picked("rules/a.md", 1.0))],
                ..case("home", &["nowhere"], covered_by("rules/a.md"))
            },
        ],
        ("lesson_relate", "covered_by") => vec![Case {
            beside: vec![(HOME_KEY, picked("nowhere", 1.0))],
            ..case(
                "covered_by",
                &["rules/a.md", NO_DOCUMENT],
                covered_by("rules/a.md"),
            )
        }],
        ("lesson_relate", "persona") => vec![case("persona", &YES_OR_NO, json!({}))],
        _ => Vec::new(),
    }
}

impl Case {
    fn read(&self, effective: Effective, option: &str, chance: f64) -> Option<String> {
        let answer = match option {
            "true" => noul(chance),
            "false" => noul(1.0 - chance),
            other => picked(other, chance),
        };
        let answers = self
            .beside
            .iter()
            .map(|(key, answer)| ((*key).to_owned(), answer.clone()))
            .chain([(self.key.to_owned(), answer)])
            .collect();
        effective(&answers, &self.ask)
    }
}

#[tokio::test]
async fn a_row_lets_an_answer_through_exactly_where_its_caller_acts_on_it() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire().await?;
    let persist = db.persist().await?;
    let rows: Vec<(String, String, Json<Cutoffs>)> = sqlx::query_as(
        "SELECT point, axis, cutoffs FROM decisions.learning_policies WHERE cutoffs IS NOT NULL",
    )
    .fetch_all(persist.pool())
    .await?;
    for composer in composers() {
        let named = format!("{} {}", composer.point, composer.axis);
        let cutoffs = rows
            .iter()
            .find(|(point, axis, _)| point == composer.point && axis == composer.axis)
            .map(|(_, _, cutoffs)| &cutoffs.0)
            .ok_or_else(|| anyhow::anyhow!("{named} has no cut-off"))?;
        let cases = cases(composer.point, composer.axis);
        assert!(!cases.is_empty(), "{named} has no case here");
        for case in &cases {
            for option in &case.options {
                for chance in (5..100)
                    .step_by(10)
                    .map(|percent| f64::from(percent) / 100.0)
                {
                    let read = case.read(composer.effective, option, chance);
                    assert_eq!(
                        read.as_deref() == Some(*option),
                        cutoffs.lets_through(option, chance),
                        "{named}: {option} at {chance} is read as {read:?}"
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn an_answer_that_is_held_back_is_read_as_what_mike_does_instead() {
    let read = |point: &str, axis: &str, option: &str, chance: f64| {
        let composer = composers()
            .into_iter()
            .find(|c| (c.point, c.axis) == (point, axis))?;
        cases(point, axis)[0].read(composer.effective, option, chance)
    };
    let held = |point: &str, axis: &str, option: &str| read(point, axis, option, 0.4);
    assert_eq!(
        held("topic_assign", "lesson_*", "deploys").as_deref(),
        Some("new")
    );
    assert_eq!(
        held("topic_assign", "lesson_*", "invented").as_deref(),
        Some("new")
    );
    assert_eq!(
        held("lesson_relation", "relation", "supersedes").as_deref(),
        Some("unrelated")
    );
    assert_eq!(
        held("recall_topic", "typed_*", "deploys").as_deref(),
        Some("none")
    );
    assert_eq!(
        read("recall_topic", "typed_*", "invented", 0.9).as_deref(),
        Some("none")
    );
    assert_eq!(
        held("lesson_audience", "audience_*", "any").as_deref(),
        Some("operator")
    );
    assert_eq!(
        held("lesson_relate", "relation_*", "merge").as_deref(),
        Some("store")
    );
    assert_eq!(
        held("lesson_shape", "lesson_*", "true"),
        None,
        "not settled"
    );
    assert_eq!(topic(&BTreeMap::new(), &json!({ "questions": {} })), None);
}

#[test]
fn a_skip_is_read_with_the_same_guard_as_live_and_not_at_all_from_a_cut_text() {
    let skip = |ask: &Value| {
        related(
            &BTreeMap::from([("relation_4".to_owned(), picked("skip", 0.9))]),
            ask,
        )
    };
    let read = |rule: &str, stored: &str| skip(&compared(rule, stored));
    assert_eq!(
        read("Run it.", "Run it with care.").as_deref(),
        Some("skip")
    );
    assert_eq!(
        read("Run `scripts/cx`.", "Run it.").as_deref(),
        Some("update"),
        "the stored lesson lacks the command"
    );
    assert_eq!(read("Run it.", &"x".repeat(LESSON_CHARS)), None);
    assert_eq!(skip(&json!({})), None);
}

#[test]
fn a_home_the_lesson_cannot_have_is_read_as_memory() {
    let read = |code: &str, beside: Option<(&str, Answer)>, ask: &Value| {
        let mut answers = BTreeMap::from([(HOME_KEY.to_owned(), picked(code, 0.9))]);
        answers.extend(beside.map(|(key, answer)| (key.to_owned(), answer)));
        home(&answers, ask)
    };
    let shown = covered_by("rules/a.md");
    let not_a_persona = Some((PERSONA_KEY, noul(0.2)));
    assert_eq!(
        read("agent", not_a_persona, &shown).as_deref(),
        Some("memory")
    );
    assert_eq!(read("nowhere", None, &shown).as_deref(), Some("memory"));
    let not_shown = Some((COVERED_KEY, picked("rules/b.md", 0.9)));
    assert_eq!(
        read("nowhere", not_shown, &shown).as_deref(),
        Some("memory")
    );
}

#[test]
fn a_covering_document_is_read_as_none_when_it_was_not_shown() {
    let read = |path: &str| {
        let answers = BTreeMap::from([
            (HOME_KEY.to_owned(), picked("nowhere", 0.9)),
            (COVERED_KEY.to_owned(), picked(path, 0.9)),
        ]);
        covered(&answers, &covered_by("rules/a.md"))
    };
    assert_eq!(read("rules/a.md").as_deref(), Some("rules/a.md"));
    assert_eq!(read(NO_DOCUMENT).as_deref(), Some(NO_DOCUMENT));
    assert_eq!(read("rules/b.md").as_deref(), Some(NO_DOCUMENT));
}

#[test]
fn a_covering_document_is_not_read_where_mike_places_nothing() {
    let shown = covered_by("rules/a.md");
    let document = || (COVERED_KEY.to_owned(), picked("rules/a.md", 0.9));
    let homeless = BTreeMap::from([document()]);
    assert_eq!(covered(&homeless, &shown), None);
    let unknown_home = BTreeMap::from([document(), (HOME_KEY.to_owned(), picked("attic", 0.9))]);
    assert_eq!(covered(&unknown_home, &shown), None);
    let unanswered = BTreeMap::from([(HOME_KEY.to_owned(), picked("memory", 0.9))]);
    assert_eq!(covered(&unanswered, &shown), None);
}
