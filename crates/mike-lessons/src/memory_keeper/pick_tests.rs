use std::collections::BTreeSet;

use anyhow::Result;
use chrono::{Duration, TimeZone};
use uuid::Uuid;

use super::super::snapshot::{ThreadEntry, ThreadLog};
use super::*;
use crate::llm::decisions::Answer;
use crate::llm::decisions::learning::example::options_in;
use crate::memory_keeper::resolve::{SessionFacts, Signal};

fn candidates() -> Vec<Pick> {
    vec![
        Pick {
            slug: "migration-work".to_owned(),
            score: 0.9,
            signals: vec![Signal::OwnLatest],
        },
        Pick {
            slug: "ui-polish".to_owned(),
            score: 0.4,
            signals: vec![Signal::RecentCheckpoint],
        },
    ]
}

fn answered_about(key: &str, p: f64, about: f64) -> Asked {
    Asked::answered(BTreeMap::from([
        (
            QUESTION.to_owned(),
            Answer::Choice {
                choice: key.to_owned(),
                probabilities: BTreeMap::from([(key.to_owned(), p)]),
                confidence: None,
            },
        ),
        (
            ABOUT.to_owned(),
            Answer::Noul {
                noul: about,
                confidence: None,
            },
        ),
    ]))
}

fn answered(key: &str, p: f64) -> Asked {
    answered_about(key, p, 0.9)
}

fn thread(slug: &str) -> ThreadFacts {
    ThreadFacts {
        slug: slug.to_owned(),
        title: format!("{slug} title"),
        goal: "finish it".to_owned(),
        goal_ends_at: None,
        status: "implementing".to_owned(),
        branch: Some("feature".to_owned()),
        worktree: None,
        last_session_uuid: None,
        last_checkpoint_at: chrono::Utc.timestamp_opt(1_794_225_600, 0).unwrap()
            - Duration::days(2),
        linked_sessions: BTreeSet::new(),
        checkout_dirs: BTreeSet::new(),
    }
}

#[test]
fn compose_chosen_thread_above_the_floor_picks_that_thread() -> Result<()> {
    let picked = compose(&answered("ui-polish", 0.8), &candidates())
        .ok_or_else(|| anyhow::anyhow!("expected a decision"))?;
    assert_eq!(picked.applied, "chosen");
    assert!(matches!(picked.resolution, Resolution::One(ref p) if p.slug == "ui-polish"));
    Ok(())
}

#[test]
fn compose_none_choice_supplies_no_thread() -> Result<()> {
    let picked = compose(&answered(NONE_KEY, 0.7), &candidates())
        .ok_or_else(|| anyhow::anyhow!("expected a decision"))?;
    assert_eq!(picked.resolution, Resolution::None);
    assert_eq!(picked.applied, "skipped");
    Ok(())
}

#[test]
fn compose_thread_below_the_floor_supplies_no_thread() -> Result<()> {
    let picked = compose(&answered("migration-work", 0.3), &candidates())
        .ok_or_else(|| anyhow::anyhow!("expected a decision"))?;
    assert_eq!(picked.resolution, Resolution::None);
    assert_eq!(picked.applied, "skipped");
    Ok(())
}

#[test]
fn compose_a_choice_is_read_only_when_the_message_is_about_a_candidate() -> Result<()> {
    for about in [0.69, 0.5, 0.1] {
        let picked = compose(&answered_about("ui-polish", 0.95, about), &candidates())
            .ok_or_else(|| anyhow::anyhow!("expected a decision"))?;
        assert_eq!(picked.resolution, Resolution::None, "{about}");
        assert_eq!(picked.applied, "skipped", "{about}");
    }
    let picked = compose(&answered_about("ui-polish", 0.95, 0.7), &candidates())
        .ok_or_else(|| anyhow::anyhow!("expected a decision"))?;
    assert_eq!(picked.applied, "chosen");
    Ok(())
}

#[test]
fn compose_without_the_presence_answer_gives_the_off_path() {
    let only_choice = Asked::answered(BTreeMap::from([(
        QUESTION.to_owned(),
        Answer::Choice {
            choice: "ui-polish".to_owned(),
            probabilities: BTreeMap::from([("ui-polish".to_owned(), 0.9)]),
            confidence: None,
        },
    )]));
    assert_eq!(compose(&only_choice, &candidates()), None);
}

#[test]
fn compose_failed_answer_gives_the_off_path() {
    assert_eq!(compose(&Asked::failed_with("timeout"), &candidates()), None);
}

#[test]
fn compose_unknown_thread_gives_the_off_path() {
    assert_eq!(compose(&answered("invented", 0.9), &candidates()), None);
}

#[test]
fn state_carries_the_message_and_the_candidates_without_the_code_guess() {
    let threads = vec![thread("migration-work"), thread("ui-polish")];
    let input = ResolveInput {
        prompt: Some("what's the status of the migration"),
        session: SessionFacts {
            session_uuid: Uuid::from_u128(1),
            cwd: None,
            branch: None,
            recent_turn_text: vec!["older", "newer"],
        },
        threads: &threads,
        now: chrono::Utc.timestamp_opt(1_794_225_600, 0).unwrap(),
    };
    let value = state(&input, "what's the status of the migration", &candidates());
    assert_eq!(
        value["operator_message"],
        "what's the status of the migration"
    );
    assert_eq!(value["recent_turns_newest_first"][0], "newer");
    assert_eq!(value["candidate_threads"][0]["slug"], "migration-work");
    for field in ["code_signals", "code_score", "branch"] {
        assert!(
            value["candidate_threads"][0].get(field).is_none(),
            "{field}"
        );
    }
    assert_eq!(value["candidate_threads"][0]["days_since_checkpoint"], 2.0);
}

#[test]
fn state_keeps_only_the_operators_words_of_each_recent_turn() {
    let threads = vec![thread("migration-work")];
    let input = ResolveInput {
        prompt: Some("continue"),
        session: SessionFacts {
            session_uuid: Uuid::from_u128(1),
            cwd: None,
            branch: None,
            recent_turn_text: vec![
                "older ask",
                "<system-reminder>\nhook output\n</system-reminder>",
                "<system-reminder>\nnoise\n</system-reminder>\nnewer ask",
            ],
        },
        threads: &threads,
        now: chrono::Utc.timestamp_opt(1_794_225_600, 0).unwrap(),
    };
    let value = state(&input, "continue", &candidates());
    assert_eq!(
        value["recent_turns_newest_first"],
        serde_json::json!(["newer ask", "older ask"])
    );
}

#[test]
fn questions_ask_which_threads_work_the_message_continues_and_whether_it_is_about_any() -> Result<()>
{
    let asked = questions(&candidates(), &[thread("migration-work")]);
    let Some(Question::Choice { instructions, .. }) = asked.get(QUESTION) else {
        anyhow::bail!("expected a choice question");
    };
    assert_eq!(
        instructions,
        "Which thread's work does `operator_message` continue?"
    );
    let Some(Question::Noul { instructions, .. }) = asked.get(ABOUT) else {
        anyhow::bail!("expected a presence noul");
    };
    assert!(
        instructions.contains("`operator_message`") && instructions.contains("`candidate_threads`")
    );
    Ok(())
}

#[tokio::test]
async fn decide_without_a_decider_leaves_the_choice_to_the_code() {
    let threads = vec![thread("migration-work")];
    let input = ResolveInput {
        prompt: Some("what's the status of the migration"),
        session: SessionFacts {
            session_uuid: Uuid::from_u128(1),
            cwd: None,
            branch: None,
            recent_turn_text: Vec::new(),
        },
        threads: &threads,
        now: chrono::Utc.timestamp_opt(1_794_225_600, 0).unwrap(),
    };
    let decided = decide(None, &input, &ProjectThreads::default()).await;
    assert_eq!(decided.resolution, None);
    assert!(decided.outcome.is_none());
}

#[test]
fn questions_offer_every_candidate_and_none() -> Result<()> {
    let threads = vec![thread("migration-work")];
    let asked = questions(&candidates(), &threads);
    let Some(Question::Choice { criteria, .. }) = asked.get(QUESTION) else {
        anyhow::bail!("expected a choice question");
    };
    let keys: Vec<&str> = criteria.keys().map(String::as_str).collect();
    assert_eq!(keys, vec!["migration-work", "none", "ui-polish"]);
    Ok(())
}

#[test]
fn questions_label_a_thread_by_its_title_even_when_the_goal_is_long() -> Result<()> {
    let mut long = thread("migration-work");
    long.goal = "g".repeat(400);
    let asked = questions(&candidates(), &[long]);
    let Some(Question::Choice { criteria, .. }) = asked.get(QUESTION) else {
        anyhow::bail!("expected a choice question");
    };
    let label = criteria
        .get("migration-work")
        .ok_or_else(|| anyhow::anyhow!("no label"))?;
    assert!(label.starts_with("migration-work title: g"));
    assert_eq!(label.chars().count(), LABEL_CHARS);
    Ok(())
}

#[test]
fn a_thread_named_in_the_message_is_picked_without_a_model_and_a_closed_one_gives_no_card() {
    let threads = vec![thread("migration-work"), thread("ui-polish")];
    let input = |prompt| ResolveInput {
        prompt: Some(prompt),
        session: SessionFacts {
            session_uuid: Uuid::from_u128(1),
            cwd: None,
            branch: None,
            recent_turn_text: Vec::new(),
        },
        threads: &threads,
        now: chrono::Utc.timestamp_opt(1_794_225_600, 0).unwrap(),
    };
    let closed = vec!["old-plan".to_owned()];
    let of = |message: &'static str| by_name(&input(message), &closed, message);
    assert!(matches!(
        of("read ui-polish and carry on"),
        Some((Resolution::One(pick), "open_thread_named")) if pick.slug == "ui-polish"
    ));
    assert_eq!(
        of("add a finding to the thread old-plan"),
        Some((Resolution::None, "closed_thread_named"))
    );
    assert_eq!(of("carry on with the migration"), None);
}

#[test]
fn what_mike_would_have_done_is_what_the_live_choice_does_with_the_same_answers() {
    let ask = json!({ "state": { "candidate_threads": [
        { "slug": "migration-work" }, { "slug": "ui-polish" }
    ] } });
    let of = |key: &str, p: f64, about: f64| {
        effective_thread(&answered_about(key, p, about).answers, &ask)
    };
    assert_eq!(of("ui-polish", 0.8, 0.9).as_deref(), Some("ui-polish"));
    assert_eq!(of("ui-polish", 0.8, 0.6).as_deref(), Some(NONE_KEY));
    assert_eq!(of("ui-polish", 0.3, 0.9).as_deref(), Some(NONE_KEY));
    assert_eq!(effective_thread(&BTreeMap::new(), &ask), None);
    let about = effective_about(&answered("ui-polish", 0.9).answers, &ask);
    assert_eq!(about.as_deref(), Some("true"));
}

#[test]
fn every_thread_on_offer_has_its_numbers_so_a_fitted_model_and_a_blind_answer_fit_the_question()
-> Result<()> {
    let threads = vec![thread("migration-work"), thread("ui-polish")];
    let input = ResolveInput {
        prompt: Some("carry on"),
        session: SessionFacts {
            session_uuid: Uuid::from_u128(1),
            cwd: None,
            branch: None,
            recent_turn_text: Vec::new(),
        },
        threads: &threads,
        now: chrono::Utc.timestamp_opt(1_794_225_600, 0).unwrap(),
    };
    let facts = state(&input, "carry on", &candidates());
    let ties = ties(&candidates());
    let Some(Question::Choice { criteria, .. }) =
        questions(&candidates(), &threads).remove(QUESTION)
    else {
        anyhow::bail!("expected a choice question");
    };
    let choice = of_the_choice(&facts, &ties);
    let named = choice.as_object().cloned().unwrap_or_default();
    assert!(options_in(named.keys()).into_iter().eq(criteria.keys()));
    let any = of_any(&facts, &ties);
    let plain = any.as_object().cloned().unwrap_or_default();
    assert!(!plain.is_empty() && options_in(plain.keys()).is_empty());
    Ok(())
}

#[test]
fn a_choice_names_the_threads_whose_cards_it_shows() {
    let entry = |id, slug: &str| ThreadEntry {
        thread_id: id,
        facts: thread(slug),
        text: std::sync::Arc::from("a card"),
        content_hash: "hash".to_owned(),
        stale_text: None,
        state_at: None,
        log: ThreadLog::default(),
    };
    let project = ProjectThreads {
        threads: vec![
            entry(21, "migration-work"),
            entry(22, "ui-polish"),
            entry(23, "not-offered"),
        ],
        closed: Vec::new(),
    };
    let named = threads_shown(&project, &candidates());
    let named: Vec<(&str, &str)> = named.iter().map(|s| (s.kind, s.id.as_str())).collect();
    assert_eq!(named, [("thread", "21"), ("thread", "22")]);
}

#[tokio::test]
async fn decide_message_of_a_peer_asks_nothing() -> Result<()> {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .connect_lazy("postgres://127.0.0.1:1/thread_pick_offline")?;
    let persist = crate::store::persistence::PersistHandle::from_pools(
        crate::store::persistence::pool_classes::PoolClasses::single(pool),
    );
    let env = DecisionEnv::new(persist, true, std::sync::Arc::default());
    let threads = vec![thread("clacks-review")];
    for prompt in [
        "<hc from=\"ab12\">Please read inbox for review feedback now</hc>",
        "<hc from=\"ab12\">Please read the thread clacks-review now</hc>",
        "From session b8e75c9b: read inbox for review feedback now",
    ] {
        let input = ResolveInput {
            prompt: Some(prompt),
            session: SessionFacts {
                session_uuid: Uuid::from_u128(1),
                cwd: None,
                branch: None,
                recent_turn_text: Vec::new(),
            },
            threads: &threads,
            now: threads[0].last_checkpoint_at,
        };
        let decided = decide(Some(&env), &input, &ProjectThreads::default()).await;
        assert!(decided.outcome.is_none(), "{prompt}");
        assert_eq!(decided.resolution, None, "{prompt}");
    }
    Ok(())
}
