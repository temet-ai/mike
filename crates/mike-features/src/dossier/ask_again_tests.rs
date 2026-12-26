use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::Utc;
use tokio::time::Instant;

use super::super::ask_again_fixture::{
    COMMIT, Fixture, NO_MERGE, NO_PUSH, PUSH_BACK, READ_AS_A_PROBE, REFUSED, TOO_SLOW, kind, row,
};
use super::{EVERY, Hourly, interjection_kinds};
use crate::dossier::asking::Asking;
use crate::dossier::directive_point::{self, Answer, Decision};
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
    let word_rule = vec![row("push allow", "withdrawn", None)];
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
            row("push forbid", "open", None),
            row("commit allow", "open", None),
            row("push allow", "withdrawn", None),
            row("merge allow", "withdrawn", None),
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
    f.prompt(session, 2, COMMIT).await?;
    f.build(&[session], Some(&env)).await?;
    assert_eq!(f.kind(session).await?, kind("print", "probe"));
    assert_eq!(
        f.directives(session).await?,
        vec![
            row("push allow", "withdrawn", None),
            row("commit allow", "open", None),
        ],
        "only words that leave no doubt allow something while nobody answers"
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
            vec![row("push allow", "withdrawn", None)]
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
    let Some(f) = Fixture::for_its_own_sessions().await? else {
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
async fn a_question_that_is_too_slow_or_refused_waits_behind_the_others() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    f.comes_back();
    let env = f.impatient_env()?;
    let mut sessions = Vec::new();
    for text in [
        &format!("please deploy what was {TOO_SLOW}"),
        &format!("please merge what was {REFUSED}"),
        COMMIT,
    ] {
        let session = f.session(None).await?;
        f.prompt(session, 0, "one").await?;
        f.prompt(session, 1, text).await?;
        sessions.push(session);
    }
    f.build(&sessions, None).await?;
    let asking = f.build_and_hear(&sessions, &env).await?;
    assert_eq!(asking, Asking::Answered);
    let open = |directive| vec![row(directive, "open", None)];
    assert_eq!(f.directives(sessions[0]).await?, open("deploy allow"));
    assert_eq!(f.directives(sessions[1]).await?, open("merge allow"));
    assert_eq!(
        f.directives(sessions[2]).await?,
        vec![row("commit allow", "open", Some("jev"))]
    );

    let newcomer = f.session(None).await?;
    f.prompt(newcomer, 0, "one").await?;
    f.prompt(newcomer, 1, "please commit the rest").await?;
    f.build(&[newcomer], None).await?;
    let order = f.in_the_order_of_the_pass(&env).await?;
    assert_eq!(order.first(), Some(&newcomer));
    assert_eq!(order.len(), 3);
    f.cleanup().await
}

#[tokio::test]
async fn a_prohibition_outlives_sentences_that_are_answered_an_hour_apart() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    let env = f.impatient_env()?;
    let session = f.session(None).await?;
    f.prompt(session, 0, "one").await?;
    f.prompt(
        session,
        1,
        "Don't push the reviewer on this. I was going to say then push, but the build is too slow.",
    )
    .await?;
    f.build(&[session], Some(&env)).await?;
    let word_rule = vec![
        row("push allow", "withdrawn", None),
        row("push forbid", "open", None),
    ];
    assert_eq!(f.directives(session).await?, word_rule);
    f.comes_back();
    f.pass(&env).await?;
    assert_eq!(f.directives(session).await?, word_rule);

    f.slow.store(false, Ordering::SeqCst);
    f.pass(&env).await?;
    assert_eq!(
        f.directives(session).await?,
        vec![
            row("push allow", "withdrawn", Some("jev")),
            row("push forbid", "open", Some("jev")),
        ]
    );
    assert_eq!(
        f.quoted(session).await?,
        vec![("push forbid".to_owned(), "then push".to_owned())]
    );
    f.cleanup().await
}

#[tokio::test]
async fn a_directive_in_force_quotes_the_sentence_that_gave_it() -> anyhow::Result<()> {
    let Some(f) = Fixture::with_the_decider_down().await? else {
        return Ok(());
    };
    let env = f.env(SettingsOverlay::default())?;
    let session = f.session(None).await?;
    f.prompt(session, 0, "one").await?;
    let text = "Please push back on the reviewer. Then push when green.";
    f.prompt(session, 1, text).await?;
    f.build(&[session], Some(&env)).await?;
    let quote = |text: &str| vec![("push allow".to_owned(), text.to_owned())];
    assert_eq!(f.quoted(session).await?, quote("Then push"));
    f.comes_back();
    f.pass(&env).await?;
    assert_eq!(f.quoted(session).await?, quote("Then push"));
    f.cleanup().await
}

#[tokio::test]
async fn a_conditional_grant_leaves_the_earlier_prohibition_in_force() -> anyhow::Result<()> {
    let Some(f) = Fixture::for_its_own_sessions().await? else {
        return Ok(());
    };
    let session = f.session(None).await?;
    f.prompt(session, 0, NO_PUSH).await?;
    f.prompt(session, 1, "please push once the checks are green")
        .await?;
    f.build(&[session], None).await?;
    assert_eq!(
        f.directives(session).await?,
        vec![
            row("push forbid", "open", None),
            row("push allow", "open", None),
        ]
    );
    f.prompt(session, 2, "please push it now").await?;
    f.build(&[session], None).await?;
    let forbid = f.directives(session).await?.into_iter().next();
    assert_eq!(forbid, Some(row("push forbid", "superseded", None)));
    f.cleanup().await
}

#[tokio::test]
async fn a_later_prohibition_opens_a_withdrawn_one_again() -> anyhow::Result<()> {
    let Some(f) = Fixture::for_its_own_sessions().await? else {
        return Ok(());
    };
    f.comes_back();
    let env = f.env(SettingsOverlay::default())?;
    let session = f.session(None).await?;
    f.prompt(session, 0, "one").await?;
    f.prompt(session, 1, "Don't push the reviewer on this.")
        .await?;
    f.build(&[session], Some(&env)).await?;
    assert_eq!(
        f.directives(session).await?,
        vec![row("push forbid", "withdrawn", Some("jev"))]
    );
    let sources = f
        .persist
        .dossier()
        .load_directive_sources(&[session])
        .await?;
    let on_another_machine = |said| {
        let units = directive_point::state::units(&sources);
        directive_point::compose::entries(&units, |_| Answer::Decided(said))
    };
    for (said, status) in [(Decision::Forbids, "open"), (Decision::Neither, "open")] {
        f.persist
            .dossier()
            .settle_directives(&on_another_machine(said))
            .await?;
        assert_eq!(
            f.directives(session).await?,
            vec![row("push forbid", status, Some("jev"))],
            "{said:?}"
        );
    }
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
