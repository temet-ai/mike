use std::sync::atomic::Ordering;

use chrono::Utc;
use serde_json::Value;

use super::super::ask_again_fixture::{Fixture, REFUSED, TOO_SLOW};
use super::interjection_kinds;
use crate::settings::SettingsOverlay;
use crate::steerer::fleet::interjection_backfill::Tally;
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::test_support::seed_final_answers;

#[tokio::test]
async fn the_hourly_pass_fills_the_kind_of_stored_interjections_only() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    let env = f.env(SettingsOverlay::default())?;
    let session = f.session(Some("temet_work")).await?;
    let mut requests = Vec::new();
    for (minute, text) in (0..).zip([
        "Review the pull request.",
        "why are you as a reviewer rerunning the tests",
        "that was the wrong branch",
        "carry on",
        "and now the docs",
        "a prompt the intake never recorded",
    ]) {
        requests.push(f.prompt(session, minute, text).await?);
    }
    let answered: Vec<i64> = sqlx::query_scalar(
        "UPDATE memory.operator_turns SET final_assistant_text = 'answer to: ' || user_prompt
         RETURNING id",
    )
    .fetch_all(f.persist.pool())
    .await?;
    seed_final_answers(f.persist.pool(), &answered).await?;
    let old = f.session(Some("temet_work")).await?;
    f.prompt(old, 0, "Review the other one.").await?;
    let too_old = f.prompt(old, -4 * 24 * 60, "from last week").await?;
    let stored = [
        (requests[1], "why are you as a reviewer rerunning the tests"),
        (requests[2], "that was the wrong branch"),
        (too_old, "from last week"),
    ];
    for (request, text) in stored {
        assert!(
            f.persist
                .dossier()
                .record_interjection(request, text)
                .await?
        );
    }

    let down = interjection_kinds(&env, Utc::now()).await?;
    assert_eq!((down.found, down.classified), (1, 0));
    assert_eq!(f.calls().await, 1, "the pass stops when nobody answers");
    assert_eq!(f.kinds_of_interjections().await?, vec![None, None, None]);

    f.comes_back();
    let up = interjection_kinds(&env, Utc::now()).await?;
    assert_eq!((up.found, up.classified), (2, 2));
    let filled = Some("stage_correction".to_owned());
    assert_eq!(
        f.kinds_of_interjections().await?,
        vec![filled.clone(), filled, None]
    );
    let asked: Vec<Value> = f
        .server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|request| request.body_json())
        .collect::<Result<_, _>>()?;
    let about_the_branch = asked
        .iter()
        .map(|body| &body["state"])
        .find(|state| state["operator_next_message"] == "that was the wrong branch");
    assert_eq!(
        about_the_branch.map(|state| &state["assistant_turn_end"]),
        Some(&Value::from(
            "answer to: why are you as a reviewer rerunning the tests"
        ))
    );
    assert_eq!(
        interjection_kinds(&env, Utc::now()).await?,
        Tally::default()
    );
    f.cleanup().await
}

#[tokio::test]
async fn an_interjection_that_is_too_slow_does_not_stop_the_pass() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    f.comes_back();
    let env = f.impatient_env()?;
    let session = f.session(Some("temet_work")).await?;
    for (minute, text) in (0..).zip([
        format!("that was {TOO_SLOW}"),
        format!("that was {REFUSED}"),
        "that was the wrong branch".to_owned(),
    ]) {
        let request = f.prompt(session, minute, &text).await?;
        f.persist
            .dossier()
            .record_interjection(request, &text)
            .await?;
    }
    let done = interjection_kinds(&env, Utc::now()).await?;
    assert_eq!(
        (done.found, done.classified, done.nobody_answers),
        (3, 1, false)
    );
    let filled = Some("stage_correction".to_owned());
    assert_eq!(
        f.kinds_of_interjections().await?,
        vec![None, None, filled.clone()]
    );
    f.slow.store(false, Ordering::SeqCst);
    let again = interjection_kinds(&env, Utc::now()).await?;
    assert_eq!(
        (again.found, again.classified),
        (2, 1),
        "a timeout and a refusal for another reason are both asked again"
    );
    assert_eq!(
        f.kinds_of_interjections().await?,
        vec![filled.clone(), None, filled]
    );
    f.cleanup().await
}

#[tokio::test]
async fn commands_and_sessions_nobody_judges_take_no_place_in_the_pass() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    f.comes_back();
    let env = f.env(SettingsOverlay::default())?;
    let session = f.session(Some("temet_work")).await?;
    let script = f.session(Some("temet_work")).await?;
    sqlx::query(
        "UPDATE sessions.sessions SET kind = 'print', kind_rule = 'entrypoint_sdk' WHERE id = $1",
    )
    .bind(script)
    .execute(f.persist.pool())
    .await?;
    let command = "/statusline can we remove the clock";
    for minute in 0..51 {
        let request = f.prompt(session, minute, command).await?;
        f.persist
            .dossier()
            .record_interjection(request, command)
            .await?;
    }
    let words = "that was the wrong branch";
    for (at, whose) in [(60, script), (61, session)] {
        let request = f.prompt(whose, at, words).await?;
        f.persist
            .dossier()
            .record_interjection(request, words)
            .await?;
    }
    let done = interjection_kinds(&env, Utc::now()).await?;
    assert_eq!((done.found, done.classified), (1, 1));
    assert_eq!(f.calls().await, 1);
    let kinds = f.kinds_of_interjections().await?;
    assert_eq!(kinds.last(), Some(&Some("stage_correction".to_owned())));
    assert_eq!(kinds.iter().flatten().count(), 1);
    f.cleanup().await
}

#[tokio::test]
async fn an_interjection_in_a_session_with_a_very_long_opening_gets_its_kind() -> anyhow::Result<()>
{
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    f.comes_back();
    let session = f.session(Some("temet_work")).await?;
    let opening = f.prompt(session, 0, "Review the pull request.").await?;
    let turn: i64 = sqlx::query_scalar(
        "UPDATE memory.operator_turns SET final_assistant_text = $2
          WHERE start_request_id = $1 RETURNING id",
    )
    .bind(opening)
    .bind("a".repeat(60_000))
    .fetch_one(f.persist.pool())
    .await?;
    seed_final_answers(f.persist.pool(), &[turn]).await?;
    let words = "that was the wrong branch";
    let request = f.prompt(session, 1, words).await?;
    f.persist
        .dossier()
        .record_interjection(request, words)
        .await?;

    let done = interjection_kinds(&f.env_of_the_local_model(), Utc::now()).await?;
    assert_eq!((done.found, done.classified), (1, 1));
    let sent = f.server.received_requests().await.unwrap_or_default();
    let asked: Value = sent
        .last()
        .map(|request| request.body_json())
        .transpose()?
        .unwrap_or_default();
    let state = asked["state"].as_str().unwrap_or_default();
    assert!(state.contains(words) && state.chars().count() <= 8_000);
    f.cleanup().await
}
