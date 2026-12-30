use serde_json::json;

use crate::lesson_receipts::candidates::tests::{hold, read_as};
use crate::lesson_use::evidence::Said;
use crate::lesson_use::examples::examples;
use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

#[tokio::test]
async fn evidence_has_what_was_known_at_the_supply_and_leaves_reserved_families_out()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Run `scripts/cx` for every build").await?;
    f.received(lesson, 3, "used").await?;
    let unexplained = f.received(lesson, 4, "used").await?;
    sqlx::query("UPDATE memory.operator_turns SET user_prompt = 'ask ' || start_request_id")
        .execute(f.handle.pool())
        .await?;
    sqlx::query("UPDATE memory.supplied_items SET chance = 0.05 WHERE id = $1")
        .bind(unexplained)
        .execute(f.handle.pool())
        .await?;
    let evidence = f.rebuilt().await?;
    let found = examples(&evidence, f.database_now().await?);
    assert_eq!(
        found.len(),
        1,
        "a drawn supply without its decision is in neither group"
    );
    let supply = &evidence.supplies[0];
    assert_eq!(supply.family_id, supply.session_id);
    assert!(!supply.program && supply.recorded.is_none());
    assert!(supply.state.is_some());
    assert_eq!(supply.prompt, Some(format!("ask {}", f.requests[3])));
    assert_eq!(
        supply.earlier_ask, None,
        "the turn before was still open when the lesson was given"
    );

    sqlx::query(
        "INSERT INTO decisions.learning_reserved_groups (group_key, reason)
         VALUES ('session:' || $1, 'test')",
    )
    .bind(supply.session_id)
    .execute(f.handle.pool())
    .await?;
    assert!(f.rebuilt().await?.supplies.is_empty());
    assert!(
        f.handle
            .lessons()
            .lesson_records(&[lesson])
            .await?
            .is_empty(),
        "the live record leaves it out too"
    );
    f.db.cleanup().await
}

#[tokio::test]
async fn a_check_by_hand_ends_only_a_receipt_that_it_contradicts() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Run `scripts/cx` for every build").await?;
    let used = f.received(lesson, 2, "used").await?;
    let ignored = f.received(lesson, 3, "ignored").await?;
    let before = f.handle.lessons().selection_evidence_mark().await?;
    let standing_after = |used_by_hand: &'static str, ignored_by_hand: &'static str| {
        let f = &f;
        async move {
            sqlx::query(
                "INSERT INTO memory.supplied_item_verdicts
                        (supplied_item_id, verdict, rationale, model, input_text, hand_verdict,
                         hand_checked_by, hand_checked_at)
                 SELECT u.item, 'used', 'test', 'claude/sonnet', '', u.said, 'operator', now()
                   FROM unnest($1::bigint[], $2::text[]) AS u(item, said)
                 ON CONFLICT (supplied_item_id) DO UPDATE
                    SET hand_verdict = excluded.hand_verdict, hand_checked_at = now()",
            )
            .bind([used, ignored])
            .bind([used_by_hand, ignored_by_hand])
            .execute(f.handle.pool())
            .await?;
            let found = examples(&f.rebuilt().await?, f.database_now().await?);
            anyhow::Ok(found.iter().map(|row| row.item_id).collect::<Vec<_>>())
        }
    };
    assert_eq!(
        standing_after("came_back", "corrected_anyway").await?,
        [used, ignored],
        "followed and still corrected is used; not followed and corrected is ignored"
    );
    assert_eq!(standing_after("used", "came_back").await?, [used]);
    assert_eq!(
        standing_after("not_applicable", "ignored").await?,
        [ignored]
    );
    let after = f.handle.lessons().selection_evidence_mark().await?;
    assert_ne!(after, before, "a check by hand is new evidence");
    f.db.cleanup().await
}

#[tokio::test]
async fn a_drawn_lesson_that_matched_too_weakly_or_was_chosen_is_no_case() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Run `scripts/cx` for every build").await?;
    let item = f.received(lesson, 3, "used").await?;
    let attempt = uuid::Uuid::new_v4();
    sqlx::query(
        "UPDATE memory.supplied_items SET chance = 0.05, decision_attempt = $2 WHERE id = $1",
    )
    .bind(item)
    .bind(attempt)
    .execute(f.handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO decisions.lesson_draws
                (attempt_id, lesson_id, session_id, lesson_revision, context_id, stage, chance, drawn)
         SELECT $1, $2, session_id, 1, 0, 'model', 0.05, true
           FROM memory.supplied_items WHERE id = $3",
    )
    .bind(attempt)
    .bind(lesson)
    .bind(item)
    .execute(f.handle.pool())
    .await?;
    assert_eq!(f.rebuilt().await?.supplies.len(), 1);
    for stage in ["match", "model_need"] {
        sqlx::query("UPDATE decisions.lesson_draws SET stage = $2 WHERE attempt_id = $1")
            .bind(attempt)
            .bind(stage)
            .execute(f.handle.pool())
            .await?;
        assert!(f.rebuilt().await?.supplies.is_empty(), "{stage}");
    }
    f.db.cleanup().await
}

async fn left_out(f: &SituationFixture) -> anyhow::Result<()> {
    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('test', '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions (session_id, operator_turn_id, reason, import_batch_id)
         SELECT s.id, NULL, 'probe_prompt', batch.id
           FROM batch, sessions.sessions s WHERE s.session_uuid = $1",
    )
    .bind(f.session)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn a_lesson_kept_back_is_a_case_with_every_turn_it_came_from_until_its_session_is_left_out()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lessons = || f.handle.lessons();
    sqlx::query(
        "UPDATE requests.requests r SET operator_turn_id = t.id
           FROM memory.operator_turns t WHERE t.start_request_id = r.id",
    )
    .execute(f.handle.pool())
    .await?;
    let before = lessons().selection_evidence_mark().await?;
    let text = "Before deploying, read the log.";
    let (item, _) = hold(&f.handle, f.requests[4], (text, json!({}))).await?;
    let (bare, _) = hold(&f.handle, f.requests[4], (text, json!({"numbers": false}))).await?;
    read_as(&f.handle, item, (false, true)).await?;
    read_as(&f.handle, bare, (true, true)).await?;
    assert_ne!(lessons().selection_evidence_mark().await?, before);

    let evidence = f.rebuilt().await?;
    let found = examples(&evidence, f.database_now().await?);
    let cases: Vec<_> = found.iter().map(|row| (row.item_id, row.said)).collect();
    let said = Said {
        applied: Some(false),
        used: None,
    };
    assert_eq!(cases, [(-item, said)], "without its numbers it is no case");
    assert_eq!(found[0].turns.len(), 4, "its own and the three before it");

    left_out(&f).await?;
    assert!(f.rebuilt().await?.kept_back.is_empty());
    f.db.cleanup().await
}

#[tokio::test]
async fn a_lesson_an_old_decision_kept_back_is_a_training_case_with_inputs_worked_out_again()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    sqlx::query(
        "UPDATE requests.requests r SET operator_turn_id = t.id
           FROM memory.operator_turns t WHERE t.start_request_id = r.id",
    )
    .execute(f.handle.pool())
    .await?;
    let text = "Before deploying, read the log.";
    let old = json!({"past": true, "linked": false, "revision": "", "numbers": false});
    let (item, lesson) = hold(&f.handle, f.requests[4], (text, old)).await?;
    read_as(&f.handle, item, (false, true)).await?;
    assert!(
        f.rebuilt().await?.supplies.is_empty(),
        "its request is not known"
    );

    sqlx::query(
        "INSERT INTO decisions.past_lesson_requests (opportunity_id, request_id, checked_at)
         SELECT opportunity_id, $2, now() FROM decisions.items WHERE id = $1",
    )
    .bind(item)
    .bind(f.requests[4])
    .execute(f.handle.pool())
    .await?;
    read_as(&f.handle, item, (false, true)).await?;
    let evidence = f.rebuilt().await?;
    assert_eq!(evidence.supplies.len(), 1);
    assert_eq!(evidence.supplies[0].lesson, text);
    assert!(evidence.kept_back.is_empty(), "it is no live hold");
    let found = examples(&evidence, f.database_now().await?);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].item_id, found[0].lesson_id), (-item, lesson));
    assert_eq!(
        found[0].said,
        Said {
            applied: Some(false),
            used: None
        }
    );
    assert!(found[0].only_trains && found[0].rebuilt && found[0].lesson_row.is_some());
    f.db.cleanup().await
}
