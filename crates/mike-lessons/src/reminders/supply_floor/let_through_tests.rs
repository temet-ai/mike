use super::super::compose::Supply;
use super::super::{Candidate, Context, decided, is_held, rows::keep_for_prompt, rows_tests};
use super::{Share, draw, draw_at_a_step};

fn held(ids: &[i64], situations: Vec<(i64, f64)>) -> Supply {
    Supply {
        hold: ids.to_vec(),
        situations,
        ..Supply::default()
    }
}

fn lesson(id: i64, situational: bool) -> Candidate<'static> {
    Candidate {
        id,
        kind: "correction",
        text: "a rule",
        situational,
        topic_line: false,
    }
}

#[test]
fn five_percent_of_the_held_lessons_go_out_and_the_same_ones_each_time() {
    let ids: Vec<i64> = (1..=20_000).collect();
    let lessons: Vec<_> = ids.iter().map(|id| lesson(*id, false)).collect();
    let supply = held(&ids, Vec::new());
    let picked = Share::percent(5).picks(("a-session", 7), &supply, &lessons);
    let percent = picked.len() as f64 / 200.0;
    assert!((percent - 5.0).abs() < 0.6, "{percent}");
    let again = Share::percent(5).picks(("a-session", 7), &supply, &lessons);
    assert_eq!(picked, again);
    let none = Share::percent(0).picks(("a-session", 7), &supply, &lessons);
    assert!(none.is_empty());
}

#[test]
fn a_kept_lesson_and_one_whose_situation_has_not_come_up_are_never_let_through() {
    let supply = Supply {
        keep: vec![1],
        not_yet: vec![2],
        ..held(&[3, 4, 5], vec![(3, 0.34), (4, 0.35)])
    };
    let lessons = [
        lesson(1, false),
        lesson(2, true),
        lesson(3, true),
        lesson(4, true),
        lesson(5, true),
    ];
    let picked = Share::percent(100).picks(("s", 0), &supply, &lessons);
    assert_eq!(picked, [4], "5 has no answer about its situation");
}

#[test]
fn a_held_worked_example_is_never_let_through() {
    let example = Candidate {
        text: "Previously, when a build stalls on a lock, end the process that owns it. \
               Verified by a finished build. Limits: one host.",
        ..lesson(1, true)
    };
    let supply = held(&[1, 2], vec![(1, 0.9), (2, 0.9)]);
    let share = Share::percent(100).in_any_situation();
    let lessons = [example, lesson(2, true)];
    assert_eq!(share.picks(("s", 0), &supply, &lessons), [2]);
    assert_eq!(share.eligible(&supply, &lessons), [2], "it has no chance");
}

#[test]
fn the_record_keeps_jevs_hold_beside_what_went_out_and_its_chance() {
    let mut supply = held(&[2, 3], Vec::new());
    assert_eq!(supply.json().get("let_through"), None);
    supply.let_through = vec![3];
    supply.let_through_chance = 0.05;
    let recorded = supply.json();
    assert_eq!(recorded["hold"], serde_json::json!([2, 3]));
    assert_eq!(recorded["let_through"], serde_json::json!([3]));
    assert_eq!(recorded["let_through_chance"], serde_json::json!(0.05));
    assert_eq!(supply.applied(), "held");
}

#[tokio::test]
async fn a_lesson_let_through_goes_out_once_and_counts_as_sent() -> anyhow::Result<()> {
    let db = rows_tests::shared_db().await?;
    let persist = db.persist().await?;
    let server = rows_tests::stub(200, rows_tests::reply(&[(1, 0.9), (2, 0.2)])).await;
    let decider = rows_tests::decider(&server, &persist);
    let session = rows_tests::ready_session(&persist).await?;
    let context = |share| Context {
        session: &session,
        text: "editing the parser",
        let_through: share,
        ..Context::default()
    };
    let rows = vec![lesson(1, false), lesson(2, false)];
    let sent = keep_for_prompt(Some(&decider), context(Share::percent(100)), rows, |row| {
        *row
    })
    .await;
    let ids: Vec<i64> = sent.rows.iter().map(|row| row.id).collect();
    assert_eq!(ids, [1, 2]);
    assert!(!is_held(&session, 2));
    assert_eq!(decided::decision(&session, 2), Some(decided::Decided::Sent));
    persist.pool().close().await;
    db.cleanup().await
}

#[test]
fn a_programs_session_can_get_any_held_lesson_but_never_a_topic_line() {
    let supply = Supply {
        not_yet: vec![1],
        ..held(&[2, 3, 4], vec![(2, 0.1), (4, 0.9)])
    };
    let topic = Candidate {
        topic_line: true,
        ..lesson(4, true)
    };
    let lessons = [lesson(1, true), lesson(2, true), lesson(3, true), topic];
    let share = Share::percent(100);
    assert!(share.picks(("s", 0), &supply, &lessons).is_empty());
    let picked = share.in_any_situation().picks(("s", 0), &supply, &lessons);
    assert_eq!(picked, [2, 3]);
}

#[test]
fn a_step_draws_only_with_a_share_that_leaves_something_to_compare() {
    let person = Share::percent(5);
    assert!(person.admits_at_a_step(false));
    assert!(
        !person.admits_at_a_step(true),
        "its situation has not come up"
    );
    assert!(person.in_any_situation().admits_at_a_step(true));
    for share in [0, 100] {
        assert!(!Share::percent(share).admits_at_a_step(false), "{share}%");
    }
}

#[test]
fn the_dice_of_a_step_are_not_those_of_the_prompt() {
    let differ = (1..=50).filter(|id| {
        let (prompt, step) = (draw("s", 3, *id), draw_at_a_step("s", 3, *id));
        assert!((0.0..1.0).contains(&step));
        (prompt < 0.5) != (step < 0.5)
    });
    assert!((15..=35).contains(&differ.count()));
    assert!((draw_at_a_step("s", 3, 7) - draw_at_a_step("s", 3, 7)).abs() < f64::EPSILON);
}
