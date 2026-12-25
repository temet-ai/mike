use super::*;

const FIGURE_SQL: &str =
    include_str!("../../store/persistence/migrations/20261231230300_one_sided_labels.sql");

fn figure_actor_array() -> Vec<String> {
    let opening = "c.actor = ANY (ARRAY[";
    let start = FIGURE_SQL.find(opening).map_or(0, |at| at + opening.len());
    let end = FIGURE_SQL[start..].find(']').map_or(start, |at| start + at);
    FIGURE_SQL[start..end]
        .split(',')
        .map(|name| name.trim().trim_matches('\'').to_owned())
        .filter(|name| !name.is_empty())
        .collect()
}

#[test]
fn session_actor_names_match_figure_sql() {
    let in_sql = figure_actor_array();
    let in_code: Vec<String> = SESSION_ACTORS.iter().map(|s| (*s).to_owned()).collect();
    assert_eq!(in_sql, in_code);
}

#[test]
fn cap_figure_leaves_out_the_actors_admission_leaves_out() {
    let names: Vec<String> = UNCOUNTED_ACTORS
        .iter()
        .map(|actor| format!("'{actor}'"))
        .collect();
    assert!(FIGURE_SQL.contains(&format!("a.actor NOT IN ({})", names.join(", "))));
}

#[test]
fn unattended_figure_actors_are_named_in_the_figure() {
    for actor in UNATTENDED_FIGURE_ACTORS {
        assert!(FIGURE_SQL.contains(&format!("'{actor}'")), "{actor}");
        assert!(is_session_actor(actor), "{actor}");
    }
}

#[test]
fn counts_leaves_out_rejudge_eval_and_unknown_names() {
    assert!(counts("turn_judge"));
    assert!(counts("roster_side_call"));
    assert!(!counts("rejudge"));
    assert!(!counts("eval"));
    assert!(!counts("lesson_relation"));
}
