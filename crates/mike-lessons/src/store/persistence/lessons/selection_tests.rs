use serde_json::{Value, json};

use super::{FitRow, TakenBackBy};
use crate::analysis::embeddings::{EmbeddingConfig, EmbeddingService};
use crate::lesson_cache::selection_model::{Cut, Cuts, INPUTS, Priors, SelectionModel};
use crate::lesson_cache::{LessonRelevance, LessonSnapshot};
use crate::lesson_receipts::candidates::tests::{hold, read_as};
use crate::lesson_use::evidence::Said;
use crate::lesson_use::examples::examples;
use crate::lesson_use::standing::{Learnt, Retired};
use crate::lesson_worker::relevance::refresh;
use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

fn model() -> SelectionModel {
    let cut = Cut {
        hold_below: Some(0.1),
        keep_from: None,
    };
    let cuts = Cuts {
        warm: cut,
        cold: Cut::default(),
    };
    SelectionModel::new(
        vec![0.1; INPUTS],
        Some(vec![0.2; INPUTS]),
        Priors::EVEN,
        cuts,
    )
}

pub fn row(decision: &'static str, compared_with: Option<i64>) -> anyhow::Result<FitRow> {
    Ok(FitRow {
        known_at: chrono::Utc::now(),
        manifest: "a".repeat(64),
        decision,
        reason: "a test".to_owned(),
        compared_with,
        model: Some(serde_json::to_value(model())?),
        report: json!({}),
        retired: Vec::new(),
        learnt_from: Vec::new(),
        exclusions_known: Vec::new(),
    })
}

fn retired(fit_id: i64, why: &str) -> Retired {
    Retired {
        fit_id,
        why: why.to_owned(),
    }
}

async fn loaded(f: &SituationFixture) -> Option<i64> {
    let relevance = LessonRelevance::default();
    let embedder = EmbeddingService::new(&EmbeddingConfig::default());
    refresh(&relevance, &embedder, &f.handle, &LessonSnapshot::default()).await;
    relevance.fit_in_force()
}

#[tokio::test]
async fn the_newest_activated_fit_is_in_force_and_taking_it_back_restores_the_one_before()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lessons = || f.handle.lessons();
    assert_eq!(loaded(&f).await, None);
    let first = f.put_in_force(&row("activated", None)?).await?;
    let second = f.put_in_force(&row("activated", Some(first))?).await?;
    lessons()
        .store_selection_fit(&row("kept_what_runs", Some(second))?)
        .await?;
    let running = lessons().selection_in_force().await?;
    assert_eq!(running.as_ref().map(|running| running.fit_id), Some(second));
    assert_eq!(running.map(|running| running.model), Some(model()));
    assert_eq!(loaded(&f).await, Some(second));

    let mut found_harm = row("took_back", Some(second))?;
    found_harm.retired = vec![retired(second, "it harms")];
    lessons().store_selection_fit(&found_harm).await?;
    assert_eq!(loaded(&f).await, Some(first));
    let by_hand = [retired(first, "by hand")];
    assert!(
        lessons()
            .take_back_selection_fits(&by_hand, TakenBackBy::Operator)
            .await?
    );
    assert!(
        !lessons()
            .take_back_selection_fits(&by_hand, TakenBackBy::Operator)
            .await?
    );
    assert_eq!(loaded(&f).await, None);
    f.db.cleanup().await
}

#[tokio::test]
async fn a_fit_on_other_inputs_is_not_put_in_force() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let mut other = row("activated", None)?;
    other.model = Some(json!({
        "features": ["one"], "applicable": [0.0], "used": [0.0],
        "priors": Priors::EVEN, "cuts": Cuts::default(),
    }));
    f.handle.lessons().store_selection_fit(&other).await?;
    assert_eq!(f.handle.lessons().selection_in_force().await?, None);
    let kept = f.handle.lessons().selection_fits(1).await?;
    assert_eq!(kept[0].decision, "kept_what_runs");
    assert!(
        kept[0].reason.contains("other inputs"),
        "{}",
        kept[0].reason
    );
    f.db.cleanup().await
}

const CHANGED: &str = "UPDATE memory.lesson_selection_fits
                          SET model = jsonb_set(model, $2, $3) WHERE id = $1";
const WRITTEN_WRONG: &str = "UPDATE memory.lesson_selection_fits
        SET model = jsonb_set(model, $2, $3),
            model_digest = decisions.learning_text_digest(jsonb_set(model, $2, $3)::text)
      WHERE id = $1";

async fn damage(
    f: &SituationFixture,
    how: &'static str,
    (fit, place, value): (i64, &[&str], Value),
) -> anyhow::Result<()> {
    let done = sqlx::query(how)
        .bind(fit)
        .bind(place)
        .bind(value)
        .execute(f.handle.pool())
        .await?;
    anyhow::ensure!(done.rows_affected() == 1, "fit {fit}");
    Ok(())
}

#[tokio::test]
async fn a_damaged_fit_is_passed_over_for_the_newest_sound_one_and_can_be_taken_back()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lessons = || f.handle.lessons();
    let mut fits = Vec::new();
    for _ in 0..4 {
        fits.push(f.put_in_force(&row("activated", None)?).await?);
    }
    let hold_below: &[&str] = &["cuts", "warm", "hold_below"];
    damage(&f, CHANGED, (fits[3], hold_below, json!(0.2))).await?;
    damage(&f, WRITTEN_WRONG, (fits[2], hold_below, json!(7.0))).await?;
    damage(&f, WRITTEN_WRONG, (fits[1], &["applicable"], json!("none"))).await?;

    let running = lessons().selection_in_force().await?;
    assert_eq!(running.map(|running| running.fit_id), Some(fits[0]));
    assert_eq!(loaded(&f).await, Some(fits[0]));
    let standing = lessons().standing_selections().await?;
    let standing: Vec<i64> = standing.iter().map(|one| one.fit.fit_id).collect();
    assert_eq!(standing, [fits[0]]);
    let out = lessons().fits_that_cannot_run().await?;
    let why: Vec<_> = out
        .iter()
        .map(|one| (one.fit_id, one.why.as_str()))
        .collect();
    assert_eq!(why.len(), 3, "{why:?}");
    for ((fit, why), (damaged, says)) in why.into_iter().zip([
        (fits[3], "changed after it was stored"),
        (fits[2], "holds below something that is no share (warm)"),
        (fits[1], "cannot be read"),
    ]) {
        assert!(fit == damaged && why.contains(says), "{fit}: {why}");
    }

    assert!(
        lessons()
            .take_back_selection_fits(&out, TakenBackBy::Mike)
            .await?
    );
    assert!(lessons().fits_that_cannot_run().await?.is_empty());
    assert_eq!(loaded(&f).await, Some(fits[0]));
    damage(&f, CHANGED, (fits[0], &["cuts"], json!({}))).await?;
    assert_eq!(lessons().selection_in_force().await?, None);
    f.db.cleanup().await
}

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
async fn a_replaced_fit_that_harms_cannot_come_back_and_what_a_fit_learnt_from_is_kept()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lessons = || f.handle.lessons();
    let first = f.put_in_force(&row("activated", None)?).await?;
    let learnt = Learnt {
        item_id: 11,
        family_id: 5,
        revision: 2,
        applied: Some(false),
        used: None,
    };
    let mut better = row("activated", Some(first))?;
    better.retired = vec![retired(first, "it harms")];
    better.learnt_from = vec![learnt];
    let second = f.put_in_force(&better).await?;
    let by: Vec<Option<String>> = lessons()
        .selection_fits(5)
        .await?
        .into_iter()
        .map(|fit| fit.taken_back_by)
        .collect();
    assert_eq!(by, [None, Some("mike".to_owned())]);
    let standing = lessons().standing_selections().await?;
    assert_eq!(standing.len(), 1);
    assert_eq!(standing[0].fit.fit_id, second);
    assert_eq!(standing[0].learnt_from, [learnt]);

    let by_hand = [retired(second, "by hand")];
    assert!(
        lessons()
            .take_back_selection_fits(&by_hand, TakenBackBy::Operator)
            .await?
    );
    assert_eq!(lessons().selection_in_force().await?, None);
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
async fn a_drawn_lesson_that_matched_too_weakly_or_was_chosen_is_no_case_for_a_fit()
-> anyhow::Result<()> {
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

    let mut fit = row("activated", None)?;
    fit.learnt_from = found.iter().map(Learnt::of).collect();
    let fit = lessons().store_selection_fit(&fit).await?;
    assert!(lessons().fits_that_cannot_run().await?.is_empty());
    left_out(&f).await?;
    let out = lessons().fits_that_cannot_run().await?;
    assert_eq!(out.iter().map(|one| one.fit_id).collect::<Vec<_>>(), [fit]);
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
