use serde_json::json;

use super::*;

fn state(message: &str) -> Value {
    json!({
        "operator_message": message,
        "recent_turns_newest_first": ["the migration failed on the index"],
        "candidate_threads": [
            { "slug": "migration-work", "title": "Move the tables", "goal": "every index rebuilt",
              "status": "active", "days_since_checkpoint": 2.0 },
            { "slug": "ui-polish", "title": "Polish the pages", "goal": "one look",
              "status": "active", "days_since_checkpoint": 0.0 },
        ],
    })
}

fn tied(slug: &str) -> Ties {
    Ties::from([(
        slug.to_owned(),
        Tie {
            linked: true,
            latest: true,
        },
    )])
}

fn number(value: &Value, name: &str) -> f64 {
    value[name].as_f64().unwrap_or(f64::NAN)
}

#[test]
fn the_thread_whose_words_the_message_holds_leads() {
    let numbers = of_the_choice(&state("polish the settings pages"), &Ties::new());
    assert!(number(&numbers, "opt/ui-polish/said") > 0.5);
    assert_eq!(number(&numbers, "opt/migration-work/said"), 0.0);
    assert!(number(&numbers, "opt/ui-polish/said_lead") > 0.5);
    assert!(number(&numbers, "opt/migration-work/earlier") > 0.5);
    assert_eq!(number(&numbers, "opt/none/none"), 1.0);
}

#[test]
fn a_message_that_points_back_marks_the_thread_the_session_last_wrote() {
    let numbers = of_the_choice(&state("continue"), &tied("migration-work"));
    assert_eq!(
        number(&numbers, "opt/migration-work/latest_and_points_back"),
        1.0
    );
    assert_eq!(
        number(&numbers, "opt/ui-polish/latest_and_points_back"),
        0.0
    );
    assert_eq!(number(&numbers, "opt/none/none_points_back"), 1.0);
}

#[test]
fn every_option_offered_has_a_block_and_only_flat_numbers_are_given() {
    let numbers = of_the_choice(&state("anything"), &Ties::new());
    let named = numbers.as_object().cloned().unwrap_or_default();
    assert!(named.values().all(Value::is_number));
    for option in ["migration-work", "ui-polish", NONE_KEY] {
        assert!(
            named
                .keys()
                .any(|k| k.starts_with(&format!("opt/{option}/")))
        );
    }
}

#[test]
fn the_same_stored_facts_give_the_same_numbers_after_a_round_trip() -> anyhow::Result<()> {
    let state = state("polish the settings pages");
    let stored: Value = serde_json::from_str(&state.to_string())?;
    let ties = tied("ui-polish");
    assert_eq!(of_the_choice(&state, &ties), of_the_choice(&stored, &ties));
    assert_eq!(of_any(&state, &ties), of_any(&stored, &ties));
    Ok(())
}

#[test]
fn what_is_true_of_the_whole_list_is_given_for_the_question_about_any() {
    let numbers = of_any(&state("polish"), &tied("ui-polish"));
    assert_eq!(number(&numbers, "linked"), 1.0);
    assert_eq!(number(&numbers, "short"), 1.0);
    assert_eq!(number(&numbers, "age"), 0.0);
}
