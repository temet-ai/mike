use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::Utc;
use serde_json::Value;
use tokio::time::Instant;

use super::super::ask_again_fixture::{
    COMMIT, Fixture, NO_MERGE, NO_PUSH, PUSH_BACK, READ_AS_A_PROBE, kind, row,
};
use super::{EVERY, Hourly, interjection_kinds};
use crate::dossier::directive_point;
use crate::session_state::actors::calls;
use crate::settings::SettingsOverlay;
use crate::steerer::fleet::interjection_backfill::Tally;
use crate::store::persistence::dossier_repo::DossierPersist as _;

#[tokio::test]
async fn a_later_answer_corrects_the_directive_and_the_probe_kind_of_the_word_rule()
-> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    let env = f.env(SettingsOverlay::default())?;
    let probe = f.session(None).await?;
    f.prompt(probe, 0, READ_AS_A_PROBE).await?;
    let told = f.session(None).await?;
    f.prompt(told, 0, PUSH_BACK).await?;

    f.build(&[probe, told], Some(&env)).await?;
    assert_eq!(f.kind(probe).await?, kind("print", "probe"));
    let word_rule = vec![row("push allow", "open", None)];
    assert_eq!(f.directives(told).await?, word_rule);

    assert_eq!(f.pass(&env).await?, vec![probe, told]);
    assert_eq!(f.kind(probe).await?, kind("print", "probe"));
    assert_eq!(f.directives(told).await?, word_rule);

    f.comes_back();
    assert_eq!(f.pass(&env).await?, vec![probe, told]);
    assert_eq!(f.kind(probe).await?, kind("unknown", "probe_rejected"));
    assert_eq!(
        f.directives(told).await?,
        vec![row("push allow", "withdrawn", Some("jev"))]
    );
    assert_eq!(f.undecided(&env).await?, Vec::<i64>::new());
    f.cleanup().await
}

#[tokio::test]
async fn a_later_answer_gives_back_what_the_word_rule_closed_and_keeps_what_it_confirms()
-> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    let env = f.env(SettingsOverlay::default())?;
    let session = f.session(None).await?;
    for (minute, text) in (0..).zip([NO_PUSH, COMMIT, PUSH_BACK, NO_MERGE]) {
        f.prompt(session, minute, text).await?;
    }
    f.build(&[session], Some(&env)).await?;
    assert_eq!(
        f.directives(session).await?,
        vec![
            row("push forbid", "superseded", None),
            row("commit allow", "open", None),
            row("push allow", "open", None),
            row("merge allow", "open", None),
        ]
    );

    f.comes_back();
    f.pass(&env).await?;
    let settled = vec![
        row("push forbid", "open", Some("jev")),
        row("commit allow", "open", Some("jev")),
        row("push allow", "withdrawn", Some("jev")),
        row("merge allow", "withdrawn", Some("jev")),
        row("merge forbid", "open", Some("jev")),
    ];
    assert_eq!(f.directives(session).await?, settled);

    let calls = f.calls().await;
    f.goes_down();
    directive_point::forget_answers_for_test();
    f.build(&[session], Some(&env)).await?;
    f.build(&[session], None).await?;
    assert_eq!(f.directives(session).await?, settled);
    assert_eq!(
        f.calls().await,
        calls,
        "a settled directive is not asked about"
    );
    f.cleanup().await
}

#[tokio::test]
async fn a_point_that_is_switched_off_leaves_the_word_rule_as_it_is() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    f.comes_back();
    let mut overlay = SettingsOverlay::default();
    for point in ["directive", "probe_session", "correction_classifier"] {
        overlay
            .decisions_point_modes
            .insert(point.to_owned(), "off".to_owned());
    }
    let env = f.env(overlay)?;
    let session = f.session(None).await?;
    f.prompt(session, 0, READ_AS_A_PROBE).await?;
    f.prompt(session, 1, PUSH_BACK).await?;
    f.build(&[session], Some(&env)).await?;
    assert_eq!(f.kind(session).await?, kind("print", "probe"));
    assert_eq!(
        f.directives(session).await?,
        vec![row("push allow", "open", None)]
    );
    assert_eq!(f.undecided(&env).await?, Vec::<i64>::new());
    assert_eq!(
        interjection_kinds(&env, Utc::now()).await?,
        Tally::default()
    );
    assert_eq!(f.calls().await, 0);
    f.cleanup().await
}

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
    sqlx::query(
        "UPDATE memory.operator_turns SET final_assistant_text = 'answer to: ' || user_prompt",
    )
    .execute(f.persist.pool())
    .await?;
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
    let asked = f.server.received_requests().await.unwrap_or_default();
    let last: Value = asked
        .last()
        .map(|request| request.body_json())
        .transpose()?
        .unwrap_or_default();
    assert_eq!(
        last["state"]["prior_turn_end"],
        "answer to: why are you as a reviewer rerunning the tests"
    );
    assert_eq!(
        interjection_kinds(&env, Utc::now()).await?,
        Tally::default()
    );
    f.cleanup().await
}

#[tokio::test]
async fn an_answer_nobody_can_use_is_no_answer() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    let env = f.env(SettingsOverlay::default())?;
    let probe = f.session(None).await?;
    f.prompt(probe, 0, READ_AS_A_PROBE).await?;
    let told = f.session(None).await?;
    f.prompt(told, 0, PUSH_BACK).await?;
    f.comes_back();
    f.unusable.store(true, Ordering::SeqCst);
    f.build(&[probe, told], Some(&env)).await?;
    for _ in 0..2 {
        assert_eq!(f.kind(probe).await?, kind("print", "probe"));
        assert_eq!(
            f.directives(told).await?,
            vec![row("push allow", "open", None)]
        );
        directive_point::forget_answers_for_test();
        assert_eq!(f.pass(&env).await?, vec![probe, told]);
    }

    f.unusable.store(false, Ordering::SeqCst);
    f.pass(&env).await?;
    assert_eq!(f.kind(probe).await?, kind("unknown", "probe_rejected"));
    assert_eq!(
        f.directives(told).await?,
        vec![row("push allow", "withdrawn", Some("jev"))]
    );
    f.cleanup().await
}

#[tokio::test]
async fn a_rejected_directive_is_stored_so_the_word_rule_cannot_write_it_afterwards()
-> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    f.comes_back();
    let env = f.env(SettingsOverlay::default())?;
    let session = f.session(None).await?;
    f.prompt(session, 0, NO_PUSH).await?;
    f.prompt(session, 1, PUSH_BACK).await?;
    f.build(&[session], Some(&env)).await?;
    let settled = vec![
        row("push forbid", "open", Some("jev")),
        row("push allow", "withdrawn", Some("jev")),
    ];
    assert_eq!(f.directives(session).await?, settled);
    directive_point::forget_answers_for_test();
    f.build(&[session], None).await?;
    assert_eq!(f.directives(session).await?, settled);
    let in_force_for_an_older_mike: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM memory.dossier_entries d
           JOIN memory.dossier_entries n
             ON n.session_id = d.session_id AND n.data->>'class' = d.data->>'class'
            AND n.data->>'polarity' <> d.data->>'polarity' AND n.effective_at > d.effective_at
          WHERE d.session_id = $1",
    )
    .bind(session)
    .fetch_one(f.persist.pool())
    .await?;
    assert_eq!(in_force_for_an_older_mike, 0);
    f.cleanup().await
}

#[tokio::test]
async fn one_question_the_model_leaves_out_does_not_hold_its_neighbours() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    f.comes_back();
    let env = f.env(SettingsOverlay::default())?;
    let session = f.session(None).await?;
    f.prompt(session, 0, "please deploy what was left out")
        .await?;
    f.prompt(session, 1, COMMIT).await?;
    let probe = f.session(None).await?;
    f.prompt(probe, 0, READ_AS_A_PROBE).await?;
    let bad_probe = f.session(None).await?;
    f.prompt(bad_probe, 0, "Reply with only what was left out")
        .await?;
    f.build(&[session, probe, bad_probe], Some(&env)).await?;
    assert_eq!(
        f.directives(session).await?,
        vec![
            row("deploy allow", "open", None),
            row("commit allow", "open", Some("jev")),
        ]
    );
    assert_eq!(f.kind(probe).await?.1, "probe_rejected");
    assert_eq!(f.kind(bad_probe).await?.1, "probe");
    assert_eq!(f.undecided(&env).await?, vec![session, bad_probe]);
    f.cleanup().await
}

#[tokio::test]
async fn the_pass_leaves_out_sessions_that_can_never_be_settled() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    let env = f.env(SettingsOverlay::default())?;
    let told = f.session(None).await?;
    f.prompt(told, 0, PUSH_BACK).await?;
    let subagent = f.session(None).await?;
    f.prompt(subagent, 0, "look it up").await?;
    f.build(&[told], Some(&env)).await?;
    assert_eq!(f.undecided(&env).await?, vec![told, subagent]);
    sqlx::query("UPDATE sessions.sessions SET kind = 'subagent', kind_rule = 'lane' WHERE id = $1")
        .bind(subagent)
        .execute(f.persist.pool())
        .await?;
    assert_eq!(f.undecided(&env).await?, vec![told]);
    calls::set_cap(1);
    calls::note_call(told);
    assert_eq!(f.undecided(&env).await?, Vec::<i64>::new());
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

#[test]
fn the_pass_is_due_once_an_hour() {
    let start = Instant::now();
    let mut hourly = Hourly::first_at(start + Duration::from_secs(600));
    assert!(!hourly.take_due(start));
    let first = start + Duration::from_secs(600);
    assert!(hourly.take_due(first));
    assert!(!hourly.take_due(first + EVERY - Duration::from_secs(1)));
    assert_eq!(hourly.due(), first + EVERY);
    assert!(hourly.take_due(first + EVERY));
}
