use super::*;

fn skills() -> Vec<(String, String)> {
    [
        ("deploy-proxy", "Deploy the proxy on every machine"),
        ("db-migrations", "Write a database migration for the proxy"),
        ("kit:phone", "Operate the phone"),
    ]
    .map(|(name, description)| (name.to_owned(), description.to_owned()))
    .to_vec()
}

fn number(value: &Value, name: &str) -> f64 {
    value[name].as_f64().unwrap_or(f64::NAN)
}

#[test]
fn the_skill_that_describes_the_message_leads_the_others() {
    let numbers = of_message("write a migration", &skills(), &History::new());
    assert!(number(&numbers, "opt/db-migrations/said_lead") > 0.0);
    assert!(number(&numbers, "opt/deploy-proxy/said_lead") < 0.0);
    assert_eq!(number(&numbers, "opt/kit:phone/said"), 0.0);
    assert_eq!(number(&numbers, "opt/none/none"), 1.0);
}

#[test]
fn how_often_a_skill_was_loaded_before_counts_only_for_that_skill() {
    let history = History::from([(
        "kit:phone".to_owned(),
        Loaded {
            sessions: 6,
            in_this_session: true,
        },
    )]);
    let numbers = of_message("tap the button", &skills(), &history);
    assert!((number(&numbers, "opt/kit:phone/loaded_before") - 7.0_f64.ln()).abs() < 1e-6);
    assert_eq!(number(&numbers, "opt/kit:phone/loaded_here"), 1.0);
    assert_eq!(number(&numbers, "opt/deploy-proxy/loaded_before"), 0.0);
}
