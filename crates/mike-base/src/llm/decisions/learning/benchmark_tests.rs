use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::benchmark::{AllKnown, Draw, Known, LEAST_KEYS, add_benchmarks};
use super::case::{Evidence, cases_of};
use super::made_up_cases::yes_no;
use super::policy::Policy;
use super::reading::Reader;
use super::study::{Setting, Study, study};

fn with_benchmarks(
    rows: &[Evidence],
    known: Result<AllKnown, String>,
    reader: Reader,
) -> anyhow::Result<(Study, Study)> {
    let policy = Policy::default();
    let setting = Setting {
        policy: &policy,
        reader,
        in_force: None,
        looks: 0,
    };
    let cases = cases_of(rows, &BTreeSet::new());
    let without = study(&cases, &setting).ok_or_else(|| anyhow::anyhow!("nothing to study"))?;
    let mut with = without.clone();
    add_benchmarks(&cases, &setting, &known, &mut with);
    Ok((without, with))
}

fn benchmarks(rows: &[Evidence], known: Vec<Known>) -> anyhow::Result<Value> {
    let known = Ok(AllKnown::new(known, &[], Vec::new()));
    let (_, with) = with_benchmarks(rows, known, Reader::OneAnswer)?;
    Ok(with.metrics["benchmarks"].clone())
}

fn known(rows: &[Evidence], fill: impl Fn(&Evidence, &mut Known)) -> Vec<Known> {
    rows.iter()
        .map(|row| {
            let mut one = Known {
                id: row.id,
                ..Known::default()
            };
            fill(row, &mut one);
            one
        })
        .collect()
}

fn each_project_has_its_own_rule() -> Vec<Evidence> {
    let mut rows = yes_no(900, 0.6);
    for row in &mut rows {
        let project = row.id % 6;
        row.features = json!({"always": 1.0});
        for one in 0..6 {
            row.features[format!("project_{one}")] = json!(f64::from(u8::from(one == project)));
        }
        row.target = (project % 2 == 0).to_string();
    }
    rows
}

#[test]
fn unseen_projects_show_what_was_learned_about_the_projects_themselves() -> anyhow::Result<()> {
    let by_project = |row: &Evidence, one: &mut Known| one.project = Some(row.id % 6);
    let own_rule = each_project_has_its_own_rule();
    let found = benchmarks(&own_rule, known(&own_rule, by_project))?;
    let project = &found["unseen"]["project"];
    assert_eq!(project["measured"], true, "{project}");
    assert_eq!(project["different"], 6);
    let seen = &project["against_having_seen_them"];
    assert_eq!(seen["before_right"], seen["pairs"]);
    assert!(
        seen["after_right"].as_u64() < seen["before_right"].as_u64(),
        "{seen}"
    );

    let same_rule = yes_no(900, 0.6);
    let found = benchmarks(&same_rule, known(&same_rule, by_project))?;
    let project = &found["unseen"]["project"];
    let low = project["against_today"]["gain_low"].as_f64();
    assert!(low.is_some_and(|low| low > 0.1), "{project}");
    assert_eq!(found["unseen"]["catalog"]["measured"], false);
    Ok(())
}

#[test]
fn unseen_without_enough_different_projects_is_unavailable() -> anyhow::Result<()> {
    let rows = yes_no(600, 0.6);
    let few = i64::try_from(LEAST_KEYS)? - 1;
    let found = benchmarks(
        &rows,
        known(&rows, |row, one| one.project = Some(row.id % few)),
    )?;
    let project = &found["unseen"]["project"];
    assert_eq!(project["measured"], false);
    assert_eq!(project["different"], few);

    let found = benchmarks(&rows, Vec::new())?;
    for what in ["project", "lesson_family", "catalog"] {
        let one = &found["unseen"][what];
        assert_eq!(one["measured"], false, "{what}");
        assert_eq!(one["test_cases"], 0, "{what}");
        assert!(one["why"].is_string(), "{what}");
    }
    Ok(())
}

#[test]
fn unseen_leaves_out_training_cases_that_do_not_say_their_project() -> anyhow::Result<()> {
    let rows = yes_no(900, 0.6);
    let half = known(&rows, |row, one| {
        one.project = (row.id % 2 == 0).then_some(row.id % 14);
    });
    let found = benchmarks(&rows, half)?;
    let project = &found["unseen"]["project"];
    assert_eq!(project["measured"], true, "{project}");
    assert_ne!(project["training_cases_that_do_not_say"], 0);
    assert_ne!(project["test_cases_that_do_not_say"], 0);
    assert_eq!(project["against_today"]["pairs"], project["test_cases"]);
    Ok(())
}

#[test]
fn lessons_that_replaced_each_other_are_one_family() -> anyhow::Result<()> {
    let rows = yes_no(900, 0.6);
    let lessons = known(&rows, |row, one| one.lesson = Some(row.id % 12));
    let rewrites = [(11, 10), (10, 9), (8, 7), (7, 9), (6, 5)];
    let all = AllKnown::new(lessons, &rewrites, Vec::new());
    let (_, with) = with_benchmarks(&rows, Ok(all), Reader::OneAnswer)?;
    let family = &with.metrics["benchmarks"]["unseen"]["lesson_family"];
    assert_eq!(family["measured"], true, "{family}");
    assert_eq!(family["different"], 7);
    Ok(())
}

#[test]
fn jev_is_compared_only_where_one_answer_was_stored() -> anyhow::Result<()> {
    let rows = yes_no(600, 0.6);
    let stored = known(&rows, |row, one| match row.id % 4 {
        0 | 1 => one.jev = Some("true".to_owned()),
        2 => one.jev_disagrees = true,
        _ => one.jev_at_another_moment = true,
    });
    let (without, with) = with_benchmarks(
        &rows,
        Ok(AllKnown::new(stored, &[], Vec::new())),
        Reader::OneAnswer,
    )?;
    let of = |rest: &[i64]| {
        let ids = without.test_ids.iter();
        ids.filter(|id| rest.contains(&(*id % 4))).count()
    };
    let jev = &with.metrics["benchmarks"]["jev"];
    assert_eq!(jev["measured"], true, "{jev}");
    assert_eq!(jev["pairs"], of(&[0, 1]));
    assert_eq!(jev["stored_answers_disagree"], of(&[2]));
    assert_eq!(jev["answered_at_another_moment"], of(&[3]));
    assert_eq!(jev["test_cases"], without.test_ids.len());

    let found = benchmarks(&rows, Vec::new())?;
    assert_eq!(found["jev"]["measured"], false);
    assert_eq!(found["jev"]["with_a_stored_answer"], 0);
    Ok(())
}

#[test]
fn jev_is_unavailable_where_the_caller_reads_whole_calls() -> anyhow::Result<()> {
    let rows = yes_no(600, 0.6);
    let stored = known(&rows, |_, one| one.jev = Some("true".to_owned()));
    let known = Ok(AllKnown::new(stored, &[], Vec::new()));
    let (_, with) = with_benchmarks(&rows, known, Reader::WholeCall(|_, _| None))?;
    assert_eq!(with.metrics["benchmarks"]["jev"]["measured"], false);
    Ok(())
}

#[test]
fn benchmarks_change_nothing_but_the_report() -> anyhow::Result<()> {
    let rows = yes_no(600, 0.6);
    let all = known(&rows, |row, one| {
        one.project = Some(row.id % 7);
        one.jev = Some("false".to_owned());
    });
    for known in [
        Ok(AllKnown::new(all, &[], Vec::new())),
        Err("the database did not answer".to_owned()),
    ] {
        let (without, mut with) = with_benchmarks(&rows, known, Reader::OneAnswer)?;
        let added = with
            .metrics
            .as_object_mut()
            .and_then(|all| all.remove("benchmarks"));
        assert!(added.is_some());
        assert_eq!(without, with);
    }
    Ok(())
}

#[test]
fn benchmarks_without_a_model_say_why() -> anyhow::Result<()> {
    let found = benchmarks(&yes_no(20, 0.6), Vec::new())?;
    for one in [
        &found["jev"],
        &found["random_draws"],
        &found["unseen"]["project"],
    ] {
        assert_eq!(
            *one,
            json!({"measured": false, "why": "no model was fitted"})
        );
    }
    Ok(())
}

#[test]
fn random_draws_count_the_ones_nobody_answered() -> anyhow::Result<()> {
    let rows = yes_no(600, 0.6);
    let last = rows.last().ok_or_else(|| anyhow::anyhow!("no rows"))?;
    let draw = |state: &str| Draw {
        asked_at: last.decided_at,
        state: state.to_owned(),
    };
    let draws = vec![draw("answered"), draw("not_answered"), draw("not_answered")];
    let known = Ok(AllKnown::new(Vec::new(), &[], draws));
    let (_, with) = with_benchmarks(&rows, known, Reader::OneAnswer)?;
    let shown = &with.metrics["benchmarks"]["random_draws"];
    assert_eq!(
        shown["test"]["by_state"],
        json!({"answered": 1, "not_answered": 2})
    );
    assert_eq!(shown["calibration"]["measured"], false);
    Ok(())
}
