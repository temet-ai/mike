use axum::extract::{Path, Query, State};
use axum::http::HeaderValue;
use serde_json::json;

use super::*;
use crate::config::ProxyConfig;
use crate::lesson_cache::selection_model::{Cuts, INPUTS, Priors, SelectionModel};
use crate::store::persistence::lessons::selection::FitRow;
use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;

fn fit(decision: &'static str) -> anyhow::Result<FitRow> {
    let model = SelectionModel::new(
        vec![0.1; INPUTS],
        Some(vec![0.2; INPUTS]),
        Priors::EVEN,
        Cuts::default(),
    );
    Ok(FitRow {
        known_at: chrono::Utc::now(),
        manifest: "c".repeat(64),
        decision,
        reason: "a test".to_owned(),
        compared_with: None,
        model: Some(serde_json::to_value(model)?),
        report: json!({ "test": { "rows": 3 } }),
        retired: Vec::new(),
        learnt_from: Vec::new(),
        exclusions_known: Vec::new(),
    })
}

fn from_the_page() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("origin", HeaderValue::from_static("http://127.0.0.1:9990"));
    headers.insert("host", HeaderValue::from_static("127.0.0.1:9990"));
    headers
}

fn take_back(why: &str) -> Json<TakeBack> {
    Json(TakeBack {
        why: why.to_owned(),
    })
}

fn status_of(answer: Result<Json<SelectionFits>, Refusal>) -> Option<StatusCode> {
    answer.err().map(|(status, _)| status)
}

#[tokio::test]
async fn on_the_fallback_database_a_fit_is_not_taken_back_and_the_page_is_told_why()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let running = f.put_in_force(&fit("activated")?).await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(f.handle.clone().into_local_fallback());
    let refused = post_take_back(
        State(state),
        from_the_page(),
        Path(running),
        take_back("it held good ones"),
    )
    .await;
    let Some((status, Json(body))) = refused.err() else {
        anyhow::bail!("a take-back that would be lost was accepted");
    };
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let said = body["error"].as_str().unwrap_or_default();
    assert!(said.contains("Nothing was changed"), "{body}");
    let still = f.handle.lessons().selection_in_force().await?;
    assert_eq!(still.map(|fit| fit.fit_id), Some(running));
    f.db.cleanup().await
}

#[tokio::test]
async fn a_fit_taken_back_by_hand_stops_deciding_here_at_once_and_stays_listed()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(f.handle.clone());
    let lessons = || f.handle.lessons();
    let lost = lessons()
        .store_selection_fit(&fit("kept_what_runs")?)
        .await?;
    let running = f.put_in_force(&fit("activated")?).await?;
    let loaded = lessons().selection_in_force().await?;
    state.lesson_cache.load().relevance.replace_model(loaded);

    let shown = |answer: Json<SelectionFits>| {
        let ids: Vec<i64> = answer.fits.iter().map(|fit| fit.id).collect();
        (answer.in_force, answer.used_here, ids)
    };
    let before = get_selection(State(state.clone()), Query(Asked { limit: None })).await;
    let before = before.map_err(|status| anyhow::anyhow!("{status}"))?;
    assert_eq!(
        shown(before),
        (Some(running), Some(running), vec![running, lost])
    );

    let elsewhere = post_take_back(
        State(state.clone()),
        HeaderMap::new(),
        Path(running),
        take_back("a script"),
    );
    assert_eq!(status_of(elsewhere.await), Some(StatusCode::FORBIDDEN));
    let empty = post_take_back(
        State(state.clone()),
        from_the_page(),
        Path(running),
        take_back(" "),
    )
    .await;
    assert_eq!(status_of(empty), Some(StatusCode::BAD_REQUEST));
    let never_ran = post_take_back(
        State(state.clone()),
        from_the_page(),
        Path(lost),
        take_back("no"),
    )
    .await;
    assert_eq!(status_of(never_ran), Some(StatusCode::NOT_FOUND));

    let after = post_take_back(
        State(state),
        from_the_page(),
        Path(running),
        take_back("it held good ones"),
    )
    .await;
    let after = after.map_err(|(status, why)| anyhow::anyhow!("{status}: {}", why.0))?;
    let why = after.fits[0].taken_back_why.clone();
    assert_eq!(why.as_deref(), Some("it held good ones"));
    assert_eq!(after.fits[0].taken_back_by.as_deref(), Some("operator"));
    assert_eq!(shown(after), (None, None, vec![running, lost]));
    f.db.cleanup().await
}

#[tokio::test]
async fn switching_fitted_models_off_or_a_failed_read_stops_the_fit_and_on_brings_it_back()
-> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let running = f.put_in_force(&fit("activated")?).await?;
    let relevance = crate::lesson_cache::LessonRelevance::default();
    relevance.replace_model(f.handle.lessons().selection_in_force().await?);
    assert_eq!(relevance.fit_in_force(), Some(running));

    reload_selection(&relevance, &f.handle, false).await;
    assert_eq!(relevance.fit_in_force(), None);

    let switch = |on: bool| {
        sqlx::query(
            "INSERT INTO config.settings (key, value) VALUES ('decision_labels.fitted_models', $1)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(json!(on))
    };
    switch(false).execute(f.handle.pool()).await?;
    reload_selection(&relevance, &f.handle, true).await;
    assert_eq!(relevance.fit_in_force(), None, "the stored switch decides");
    switch(true).execute(f.handle.pool()).await?;
    reload_selection(&relevance, &f.handle, true).await;
    assert_eq!(relevance.fit_in_force(), Some(running));
    sqlx::query("ALTER TABLE memory.lesson_selection_fits RENAME TO out_of_reach")
        .execute(f.handle.pool())
        .await?;
    reload_selection(&relevance, &f.handle, true).await;
    assert_eq!(
        relevance.fit_in_force(),
        None,
        "an unread fit decides nothing"
    );
    f.db.cleanup().await
}
