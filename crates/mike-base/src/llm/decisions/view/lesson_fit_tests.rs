use chrono::{Duration, Utc};

use crate::lesson_cache::selection_model::{Cuts, FEATURE_VERSION, INPUTS, Priors, SelectionModel};
use crate::llm::decisions::learning::cutoffs::Cutoffs;
use crate::llm::decisions::learning::model::{Kind, Model};
use crate::llm::decisions::learning::only_compared::TRAINS_SEPARATELY;
use crate::llm::decisions::learning::put_in_force_by_hand;
use crate::llm::decisions::learning::run_store::{Asked, Cause, Change, change_in_force};
use crate::llm::decisions::outcome_sync_support_tests::Env;
use crate::llm::decisions::store;
use crate::store::persistence::lesson_fits::GATES;
use crate::store::persistence::test_support::seed_fitted_model;

#[tokio::test]
async fn the_fit_that_chooses_lessons_is_chosen_until_it_is_taken_back_or_damaged()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    lesson_fit(&env).await?;
    let db = store(&env.handle);
    let since = Utc::now() - Duration::days(1);
    let chosen = || async {
        let uses = db.fits_in_use((since, since), &["lesson_supply"]).await?;
        anyhow::Ok(uses.selected.len())
    };
    assert_eq!(chosen().await?, 1);
    let learned = db.learned_at("lesson_supply", since).await?;
    assert_eq!(learned.fits[0].train, Some(900));
    assert!(learned.activations[0].in_force);
    assert!(db.learned_at("turn_judge", since).await?.fits.is_empty());

    sqlx::query(
        "UPDATE memory.lesson_selection_fits
            SET taken_back_at = now(), taken_back_why = 'loses 9% now', taken_back_by = 'operator'",
    )
    .execute(env.handle.pool())
    .await?;
    assert_eq!(chosen().await?, 0);
    let learning = db.learning_by_point(since, &["lesson_supply"]).await?;
    let why = learning.first().and_then(|l| l.taken_out_why.as_deref());
    assert_eq!(why, Some("loses 9% now"));
    let changes = db.learned_at("lesson_supply", since).await?.activations;
    assert_eq!(changes.len(), 2);
    let back = changes.iter().find(|c| c.artifact_id.is_none());
    let why = back.map(|c| (c.cause.as_str(), c.reason.as_str()));
    assert_eq!(why, Some(("by_hand", "loses 9% now")));
    sqlx::query("UPDATE memory.lesson_selection_fits SET taken_back_by = 'mike'")
        .execute(env.handle.pool())
        .await?;
    let changes = db.learned_at("lesson_supply", since).await?.activations;
    let back = changes.iter().find(|c| c.artifact_id.is_none());
    assert_eq!(back.map(|c| c.cause.as_str()), Some("worse_in_use"));
    a_damaged_lesson_fit_is_never_chosen(&env).await?;
    env.finish().await
}

async fn lesson_fit(env: &Env) -> anyhow::Result<i64> {
    lesson_fit_that(env, "activated").await
}

async fn lesson_fit_that(env: &Env, decision: &str) -> anyhow::Result<i64> {
    let model = SelectionModel::new(vec![0.1; INPUTS], None, Priors::EVEN, Cuts::default());
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.lesson_selection_fits
             (known_at, feature_version, manifest, decision, reason, model, report, gates,
              fitted_at, confirmed_at)
         VALUES (now(), $1, repeat('a', 64), $3, 'loses 2% of useful lessons', $2,
                 '{\"train\": {\"rows\": 900}}', $4, now() - interval '9 days',
                 CASE WHEN $3 = 'activated' THEN now() END)
         RETURNING id",
    )
    .bind(FEATURE_VERSION)
    .bind(serde_json::to_value(model)?)
    .bind(decision)
    .bind(GATES)
    .fetch_one(env.handle.pool())
    .await?)
}

type LessonFits = (
    Vec<i64>,
    Vec<i64>,
    Vec<(i64, Option<String>)>,
    Option<String>,
);

async fn lesson_fits_shown(env: &Env) -> anyhow::Result<LessonFits> {
    let (db, since) = (store(&env.handle), Utc::now() - Duration::days(1));
    let points = ["lesson_supply"];
    let uses = db.fits_in_use((since, since), &points).await?;
    let learned = db.learned_at("lesson_supply", since).await?;
    let in_force = learned.activations.iter().filter(|c| c.in_force);
    let of_a_point = db.learning_by_point(since, &points).await?;
    Ok((
        uses.selected.iter().map(|fit| fit.model).collect(),
        in_force.map(|change| change.id).collect(),
        learned
            .fits
            .into_iter()
            .map(|fit| (fit.id, fit.unusable))
            .collect(),
        of_a_point.into_iter().find_map(|row| row.unusable),
    ))
}

async fn a_damaged_lesson_fit_is_never_chosen(env: &Env) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM memory.lesson_selection_fits")
        .execute(env.handle.pool())
        .await?;
    let (older, newest) = (lesson_fit(env).await?, lesson_fit(env).await?);
    let sound = vec![(newest, None), (older, None)];
    assert_eq!(
        lesson_fits_shown(env).await?,
        (vec![newest], vec![newest], sound, None)
    );

    let changed = Some("it was changed after it was stored".to_owned());
    let hold_below = "UPDATE memory.lesson_selection_fits
                         SET model = jsonb_set(model, '{cuts,cold,hold_below}', '0.4')
                       WHERE id = $1";
    sqlx::query(hold_below)
        .bind(newest)
        .execute(env.handle.pool())
        .await?;
    let one_is_damaged = vec![(newest, changed.clone()), (older, None)];
    assert_eq!(
        lesson_fits_shown(env).await?,
        (vec![older], vec![older], one_is_damaged, None),
        "the older one is what mike uses"
    );

    sqlx::query(hold_below)
        .bind(older)
        .execute(env.handle.pool())
        .await?;
    let both_are = vec![(newest, changed.clone()), (older, changed.clone())];
    assert_eq!(
        lesson_fits_shown(env).await?,
        (Vec::new(), Vec::new(), both_are, changed)
    );
    Ok(())
}

async fn a_comparison_is_shown_apart_and_can_only_be_taken_out(env: &Env) -> anyhow::Result<()> {
    let model = Model {
        kind: Kind::YesNo,
        inputs: Vec::new(),
        answers: vec!["false".to_owned(), "true".to_owned()],
        weights: vec![Vec::new()],
        base: vec![0.0],
        temperature: 1.0,
        decides_from: 0.7,
        cutoffs: Cutoffs::none_needed(),
    };
    let question = ("lesson_supply", TRAINS_SEPARATELY, "applicable");
    let compared = seed_fitted_model(env.handle.pool(), question, &model).await?;
    let since = Utc::now() - Duration::days(1);
    let fits = store(&env.handle)
        .learned_at("lesson_supply", since)
        .await?
        .fits;
    let shown: Vec<(&str, bool)> = fits
        .iter()
        .map(|fit| (fit.variant.as_str(), fit.artifact_id.is_some()))
        .collect();
    assert_eq!(
        shown,
        [
            ("lesson_selection_v1_comparison", false),
            (TRAINS_SEPARATELY, true)
        ]
    );

    let asked = Asked {
        point: "lesson_supply".to_owned(),
        variant: TRAINS_SEPARATELY.to_owned(),
        axis: "applicable".to_owned(),
        newest_example: 0,
    };
    let refused = put_in_force_by_hand(&env.handle, &asked, Some(compared), "a test").await;
    assert!(refused.is_err_and(|why| why.to_string().contains("trains separately")));
    let as_if_put_in_before = Change {
        expected: None,
        to: Some(compared),
        cause: Cause::ByHand,
        reason: "a test",
        run_id: None,
    };
    assert!(change_in_force(&env.handle, &asked, &as_if_put_in_before).await?);
    assert!(put_in_force_by_hand(&env.handle, &asked, None, "a test").await?);
    Ok(())
}

#[tokio::test]
async fn a_lesson_fit_on_trial_is_not_chosen_and_is_told_apart_from_one_that_lost()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let since = Utc::now() - Duration::days(1);
    let fit = lesson_fit_that(&env, "candidate").await?;
    a_comparison_is_shown_apart_and_can_only_be_taken_out(&env).await?;
    let shown = || async {
        let db = store(&env.handle);
        let learning = db.learning_by_point(since, &["lesson_supply"]).await?;
        let (chosen, in_force, _, _) = lesson_fits_shown(&env).await?;
        assert!(chosen.is_empty() && in_force.is_empty());
        let last = learning.into_iter().next();
        anyhow::Ok(last.and_then(|l| l.last_fit_decision.zip(l.last_fit_reason)))
    };
    let on_trial = shown().await?;
    assert!(
        on_trial.as_ref().is_some_and(
            |(decision, why)| decision == "candidate" && why.ends_with("not reviewed yet")
        ),
        "{on_trial:?}"
    );
    sqlx::query(
        "UPDATE memory.lesson_selection_fits SET taken_back_at = now(), taken_back_by = 'mike',
                taken_back_why = 'it was too slow' WHERE id = $1",
    )
    .bind(fit)
    .execute(env.handle.pool())
    .await?;
    let failed = shown().await?;
    let failed = failed
        .as_ref()
        .map(|(decision, why)| (decision.as_str(), why.as_str()));
    assert_eq!(
        failed,
        Some(("kept", "It failed on trial: it was too slow"))
    );
    env.finish().await
}

#[tokio::test]
async fn a_lesson_fit_is_in_use_from_when_it_was_confirmed_and_only_with_todays_proofs()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let since = Utc::now() - Duration::days(1);
    lesson_fit(&env).await?;
    let selected = || async {
        let db = store(&env.handle);
        let uses = db.fits_in_use((since, since), &["lesson_supply"]).await?;
        anyhow::Ok(uses.selected.into_iter().next().map(|fit| fit.since))
    };
    assert!(selected().await?.is_some_and(|from| from > since));
    sqlx::query("UPDATE memory.lesson_selection_fits SET gates = gates - 1")
        .execute(env.handle.pool())
        .await?;
    assert_eq!(selected().await?, None);
    env.finish().await
}
