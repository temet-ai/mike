use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::lesson_cache::SessionAudience;
use crate::lesson_cache::run_rules::DeliveryStep;
use crate::lesson_delivery::{PromptLessons, PromptTopics, select_counted, topics_for_prompt};
use crate::lesson_worker::refresh::refresh_lesson_cache_inner;
use crate::lesson_worker::{LessonCache, LessonSnapshot};
use crate::project_review::test_support::lessons;
use crate::reminders::supply_floor::decided;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};

const PROJECT: i64 = 1;

fn pair() -> LessonSnapshot {
    let mut snapshot = LessonSnapshot::from_topic_fixtures(
        PROJECT,
        vec![
            ("merge without waiting for builds", None, false),
            ("merge at once without waiting for builds", None, false),
            ("merge from the release branch", None, false),
        ],
    );
    snapshot.repeats = Arc::new(HashMap::from([(1, HashSet::from([2]))]));
    snapshot
}

fn given(snapshot: &LessonSnapshot, session: &str) -> Vec<i64> {
    given_at_most(5, snapshot, session)
}

fn given_at_most(limit: usize, snapshot: &LessonSnapshot, session: &str) -> Vec<i64> {
    let mut ids: Vec<i64> = select_counted(PromptLessons {
        snapshot,
        session_id: session,
        project_id: Some(PROJECT),
        prompt: "merge without waiting for release builds",
        held: &[],
        held_versions: None,
        held_tags: &[],
        limit,
        content_only: true,
        audience: SessionAudience::Operator,
    })
    .lessons
    .iter()
    .map(|lesson| lesson.id)
    .collect();
    ids.sort_unstable();
    ids
}

#[test]
fn of_two_lessons_with_the_same_rule_only_the_newer_goes_out() {
    let session = uuid::Uuid::new_v4().to_string();
    assert_eq!(given(&pair(), &session), [2, 3]);
    let mut unrelated = pair();
    unrelated.repeats = Arc::default();
    assert_eq!(given(&unrelated, &session), [1, 2, 3]);
}

#[test]
fn the_older_one_stays_out_while_the_session_holds_the_newer() {
    let snapshot = pair();
    let session = uuid::Uuid::new_v4().to_string();
    snapshot.relevance.holdings().hold(&session, &[(2, 1)]);
    assert_eq!(given(&snapshot, &session), [3]);
}

#[tokio::test]
async fn pairs_are_read_at_nine_tenths_and_the_later_lesson_is_the_newer() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let project = seed_project(handle.pool(), "/repeats").await?;
    let texts = ["a", "b", "c", "d", "e", "f"].map(|name| format!("Rule {name}."));
    let ids = lessons(&handle, project, &texts).await?;
    sqlx::query(
        "INSERT INTO memory.lesson_relations
             (from_lesson_id, to_lesson_id, kind_id, method_id, status_id, detector_version,
              evidence_json)
         SELECT $1[r.newer], $1[r.older], k.id, m.id, s.id, 'test',
                jsonb_build_object('jev_probability', r.probability)
           FROM (VALUES (2, 1, 'refines', 'proposed', 0.98),
                        (3, 4, 'recurs', 'confirmed', 0.9),
                        (5, 1, 'refines', 'proposed', 0.89),
                        (6, 1, 'refines', 'contested', 0.99),
                        (5, 6, 'contradicts', 'proposed', 0.99))
                AS r(newer, older, kind, status, probability)
           JOIN memory.lesson_relation_kinds k ON k.code = r.kind
           JOIN memory.lesson_relation_statuses s ON s.code = r.status
           JOIN memory.lesson_relation_methods m ON m.code = 'adjudicated'",
    )
    .bind(&ids)
    .execute(handle.pool())
    .await?;
    let cache = LessonCache::default();
    refresh_lesson_cache_inner(&handle, &cache).await;
    let expected = HashMap::from([
        (ids[0], HashSet::from([ids[1]])),
        (ids[2], HashSet::from([ids[3]])),
    ]);
    assert_eq!(*cache.load().repeats, expected);
    handle.pool().close().await;
    db.cleanup().await
}

#[test]
fn a_newer_lesson_that_waits_for_its_situation_does_not_push_out_a_plain_one() {
    let session = uuid::Uuid::new_v4().to_string();
    let mut snapshot = pair();
    let situational = |snapshot: &mut LessonSnapshot, id: i64| {
        for lesson in snapshot.by_project.values_mut().flatten() {
            lesson.situational |= lesson.id == id;
        }
    };
    situational(&mut snapshot, 2);
    assert_eq!(given(&snapshot, &session), [1, 2, 3], "the model decides");
    situational(&mut snapshot, 1);
    assert_eq!(given(&snapshot, &session), [2, 3]);
}

fn topics(
    snapshot: &LessonSnapshot,
    (session, prompt): (&str, &str),
    audience: SessionAudience,
) -> Vec<i64> {
    topics_for_prompt(PromptTopics {
        snapshot,
        session,
        project_id: Some(PROJECT),
        prompt,
        limit: 3,
        beside_lessons: false,
        audience,
    })
    .iter()
    .map(|topic| topic.lesson_id)
    .collect()
}

fn three_topic_lessons() -> LessonSnapshot {
    LessonSnapshot::from_topic_fixtures(
        PROJECT,
        vec![
            ("every machine gets the release", Some("deploy"), true),
            ("merge the release", Some("releases"), true),
            ("merge the release branch first", Some("releases"), true),
        ],
    )
}

#[test]
fn a_seat_whose_run_forbids_a_step_gets_no_topic_of_that_name() {
    let session = uuid::Uuid::new_v4().to_string();
    let asked = (session.as_str(), "merge the release to every machine");
    let snapshot = three_topic_lessons();
    let seat = SessionAudience::FleetSeat {
        ruled: vec![DeliveryStep::Deploy],
    };
    assert_eq!(topics(&snapshot, asked, seat), [2]);
    assert!(topics(&snapshot, asked, SessionAudience::Operator).contains(&1));
}

#[test]
fn a_held_topic_lesson_makes_way_for_the_next_and_stays_free_for_a_recall() {
    let session = uuid::Uuid::new_v4().to_string();
    let asked = (session.as_str(), "deploy and merge the release");
    let snapshot = three_topic_lessons();
    let operator = SessionAudience::Operator;
    assert!(topics(&snapshot, asked, operator.clone()).contains(&2));
    let hold = decided::Remembered {
        lesson_id: decided::of_topic(2),
        decision: decided::Decided::Held,
        asked: None,
    };
    decided::remember(&session, decided::context_of(&session), [hold]);
    let after = topics(&snapshot, asked, operator);
    assert!(after.contains(&3) && !after.contains(&2), "{after:?}");
    assert!(!crate::reminders::supply_floor::is_held(&session, 2));
}

#[test]
fn a_repeat_takes_no_place_of_another_lesson() {
    let session = uuid::Uuid::new_v4().to_string();
    assert_eq!(given_at_most(2, &pair(), &session), [2, 3]);
    assert_eq!(given_at_most(1, &pair(), &session), [2]);
}

#[test]
fn topics_alone_leave_out_the_lessons_that_need_an_answer_for_this_prompt() {
    let session = uuid::Uuid::new_v4().to_string();
    let mut snapshot = three_topic_lessons();
    for lesson in snapshot.by_project.values_mut().flatten() {
        lesson.situational = lesson.id == 2;
    }
    let asked = (session.as_str(), "deploy and merge the release");
    let alone = topics(&snapshot, asked, SessionAudience::Operator);
    assert!(alone.contains(&3) && !alone.contains(&2), "{alone:?}");
}
