use std::sync::Arc;
use std::time::Duration;

use super::{
    Placement, card_copies, chosen_score, read_evidence, record_evidence, remember_scores,
    scored_after_prime,
};
use crate::lesson_cache::situation::WantedState;
use crate::lesson_cache::supply_hold::{LessonNews, note_lessons};
use crate::lesson_cache::{
    Ask, Choice, InjectableLesson, LessonRelevance, LessonRoute, LessonSituation, SessionAudience,
    UseEstimate,
};
use crate::lesson_worker::LessonSnapshot;
use crate::state_store::{prime_session, session_memos};
use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::SuppliedLesson;

#[test]
fn read_evidence_names_each_lesson_route_and_splits_client_cards_from_proxy_cards() {
    let original = concat!(
        r#"{"messages":[{"role":"system","content":"Lessons recorded from earlier sessions in this project:\n"#,
        r#"[lesson:12] keep it narrow\n[lesson:7] no stash\n"#,
        r#"Lesson recorded from earlier sessions in this project [lesson:9] tether line\n"#,
        r#"[keeper:aaaaaaaaaaaa]\ncard"}]}"#
    );
    let added = ["bbbbbbbbbbbb".to_owned()];
    let evidence = read_evidence("s1", original.as_bytes(), (&[3, 12], &added));
    let routes: Vec<_> = evidence
        .lessons
        .iter()
        .map(|l| (l.lesson_id, l.route))
        .collect();
    assert_eq!(
        routes,
        vec![(3, "proxy"), (12, "proxy"), (7, "mod"), (9, "tether")]
    );
    let cards: Vec<_> = evidence
        .cards
        .iter()
        .map(|c| (c.hash.as_str(), c.added_by_proxy))
        .collect();
    assert_eq!(cards, vec![("aaaaaaaaaaaa", false), ("bbbbbbbbbbbb", true)]);
}

#[test]
fn card_copies_skips_a_marker_that_is_not_twelve_hex_characters_and_counts_the_rest() {
    assert!(card_copies(b"[keeper:12345] [keeper:zzzzzzzzzzzz]").is_empty());
    assert_eq!(
        card_copies(b"x[keeper:0123456789ab]y [keeper:0123456789ab]"),
        [("0123456789ab".to_owned(), 2)]
    );
}

#[test]
fn ranker_scores_reach_the_supply_record_of_the_session_that_was_ranked() {
    let snapshot = LessonSnapshot::from_pairs([(
        1,
        vec![("correction".into(), "cache invalidation rule".into())],
    )]);
    let candidates: Vec<_> = snapshot.for_project(Some(1)).iter().collect();
    let session = "supplied-tests-session";
    let chosen = snapshot.relevance.select(
        &candidates,
        crate::lesson_cache::Ask {
            session,
            query: "cache invalidation rule",
            limit: 1,
            audience: crate::lesson_cache::SessionAudience::Operator,
            topic_only: None,
        },
    );
    let Some(lesson) = chosen.first() else {
        panic!("the ranker chose nothing");
    };
    let score = chosen_score(session, lesson.id);
    assert!(score.is_some_and(|s| s > 0.0));
    assert_eq!(chosen_score("another-session", lesson.id), None);
    remember_scores(session, &[]);
    let evidence = read_evidence(session, b"", (&[lesson.id], &[]));
    assert_eq!(evidence.lessons[0].score, score);
}

fn candidate(id: i64, text: &str) -> InjectableLesson {
    InjectableLesson {
        id,
        kind: "correction".to_owned(),
        text: text.to_owned(),
        topic: None,
        agent_id: None,
        revision: 1,
        route: LessonRoute::Injection,
        source_session: None,
        audience: None,
        situational: false,
    }
}

async fn chosen_in_state(session: &str, lessons: &[InjectableLesson]) -> bool {
    let relevance = LessonRelevance::default();
    relevance.take_pending("model", None).await;
    let history = LessonSituation {
        lesson_id: lessons[0].id,
        used_mean: Some(vec![1.0, 0.0]),
        used_n: 3,
        not_used_mean: Some(vec![0.0, 1.0]),
        not_used_n: 3,
    };
    relevance.replace_situations("model", vec![history]).await;
    let wanted = WantedState::new(session, "cache one two", "cache one two");
    let noted = relevance
        .note_state("model", &wanted, &[1.0, 0.0], &[])
        .await;
    let chosen = relevance.select(
        &lessons.iter().collect::<Vec<_>>(),
        Ask {
            session,
            query: "cache one two",
            limit: 2,
            audience: SessionAudience::Operator,
            topic_only: None,
        },
    );
    noted && chosen.len() == 2
}

#[tokio::test]
async fn record_evidence_writes_chosen_by_and_situation_score() -> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let mut ids = Vec::new();
    for text in ["cache rule one", "cache rule two", "carried by the client"] {
        ids.push(f.lesson(text).await?);
    }
    let session = f.session.to_string();
    session_memos().install_source(Arc::new(f.handle.clone()));
    prime_session(&session, Duration::from_secs(5)).await;
    let lessons = [
        candidate(ids[0], "cache one"),
        candidate(ids[1], "cache two"),
    ];
    assert!(chosen_in_state(&session, &lessons).await);

    note_lessons(&session, &[(ids[2], 1)], LessonNews::Supplied(None));
    let original = format!(
        r#"{{"messages":[{{"role":"system","content":"Lesson recorded from earlier sessions in this project [lesson:{}] tether line"}}]}}"#,
        ids[2]
    );
    let evidence = read_evidence(&session, original.as_bytes(), (&ids[..2], &[]));
    let evidence = scored_after_prime(&session, evidence).await;
    let supply = (f.requests[0], f.session);
    record_evidence(&f.handle, supply, &evidence, Placement::default()).await;

    let rows: Vec<(i64, String, Option<String>, Option<f64>)> = sqlx::query_as(
        "SELECT lesson_id, route, chosen_by, situation_score FROM memory.supplied_items
          WHERE request_id = $1 ORDER BY lesson_id",
    )
    .bind(f.requests[0])
    .fetch_all(f.handle.pool())
    .await?;
    let text = || Some("text".to_owned());
    assert_eq!(
        rows,
        vec![
            (ids[0], "proxy".into(), Some("situation".into()), Some(1.0)),
            (ids[1], "proxy".into(), text(), None),
            (ids[2], "tether".into(), text(), None),
        ]
    );
    Ok(())
}

type EstimateRow = (Option<f64>, Option<i32>, Option<i64>, Option<bool>);

#[tokio::test]
async fn record_supplied_lessons_writes_use_probability_fan_and_calibration_id()
-> anyhow::Result<()> {
    let f = SituationFixture::shared().await?;
    let (chosen, carried) = (
        f.lesson("cache rule").await?,
        f.lesson("carried by the client").await?,
    );
    let calibration: i64 = sqlx::query_scalar(
        "INSERT INTO memory.lesson_use_calibrations
                (adopted, weights, floor, train_rows, held_out_rows, held_out_log_loss,
                 in_force_log_loss, bands, at_floor)
         VALUES (false, '{}', 0.1, 1, 1, 0.1, 0.1, '{}', '{}') RETURNING id",
    )
    .fetch_one(f.handle.pool())
    .await?;
    let lesson = |lesson_id, estimate| SuppliedLesson {
        lesson_id,
        route: "proxy",
        score: Some(0.4),
        choice: Some(Choice {
            estimate,
            ..Choice::TEXT
        }),
        supplies: None,
    };
    let estimate = UseEstimate {
        probability: 0.31,
        fan: 4,
        by_words: true,
        calibration: Some(calibration),
    };
    let supplied = [lesson(chosen, Some(estimate)), lesson(carried, None)];
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[1], f.session, &supplied, Placement::default())
        .await?;
    let rows: Vec<EstimateRow> = sqlx::query_as(
        "SELECT use_probability, fan, calibration_id, matched_by_words FROM memory.supplied_items
          WHERE request_id = $1 ORDER BY lesson_id",
    )
    .bind(f.requests[1])
    .fetch_all(f.handle.pool())
    .await?;
    assert_eq!(
        rows,
        [
            (Some(0.31), Some(4), Some(calibration), Some(true)),
            (None, None, None, None)
        ]
    );
    Ok(())
}
