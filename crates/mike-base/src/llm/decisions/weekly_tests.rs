use std::collections::BTreeMap;

use chrono::{TimeZone as _, Utc};
use serde_json::json;

use super::{Agreed, weeks_until};
use crate::llm::decisions::outcome_sync_support_tests::{Env, NewRecord};

#[test]
fn weeks_run_from_monday_and_end_with_the_current_one() -> anyhow::Result<()> {
    let friday = Utc
        .with_ymd_and_hms(2026, 12, 25, 19, 0, 0)
        .single()
        .ok_or_else(|| anyhow::anyhow!("no such time"))?;
    let weeks: Vec<String> = weeks_until(friday)
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(weeks.len(), 8);
    assert_eq!(weeks[0], "2026-11-02");
    assert_eq!(weeks[7], "2026-12-21");
    Ok(())
}

async fn label(env: &Env, record: i64, label: &str, writer: &str) -> anyhow::Result<()> {
    let source = match writer {
        "operator" => "typed_by_the_operator",
        "claude" => "second_answer",
        "unsure" => "sonnet_rejudge",
        _ => "sent_card_verdict",
    };
    sqlx::query(
        "INSERT INTO decisions.outcomes (record_id, label, label_source, writer)
         VALUES ($1, $2, $3, CASE WHEN $4 = 'unsure' THEN 'claude' ELSE $4 END)",
    )
    .bind(record)
    .bind(label)
    .bind(source)
    .bind(writer)
    .execute(env.handle.pool())
    .await?;
    Ok(())
}

async fn answered_by(env: &Env, record: i64, model: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE decisions.records SET model_requested = $2, latency_ms = 300 WHERE id = $1",
    )
    .bind(record)
    .bind(model)
    .execute(env.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn each_answerer_has_its_own_rates_with_and_without_jevs_labels() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let jev = [
        env.record(NewRecord::new("turn_judge", "sent")).await?,
        env.record(NewRecord::new("turn_judge", "sent")).await?,
        env.record(NewRecord::new("turn_judge", "sent")).await?,
    ];
    let other = env.record(NewRecord::new("turn_judge", "none")).await?;
    for record in jev {
        answered_by(&env, record, "typesafe/jev-1.14-20261014").await?;
    }
    answered_by(&env, other, "learned/turn_judge@1").await?;
    label(&env, jev[0], "right", "jev").await?;
    label(&env, jev[1], "wrong", "claude").await?;
    label(&env, jev[1], "right", "jev").await?;
    label(&env, other, "right", "operator").await?;

    let weeks = weeks_until(Utc::now());
    let found = crate::llm::decisions::store(&env.handle)
        .weekly_answers(&weeks)
        .await?;

    assert_eq!(found.len(), 2);
    let (theirs, jevs) = (&found[1], &found[0]);
    assert_eq!((jevs.answerer.as_str(), jevs.calls), ("jev", 3));
    assert_eq!(jevs.week, weeks[7]);
    assert_eq!(jevs.latency_p50_ms, Some(300.0));
    assert_eq!((jevs.checked_right, jevs.checked), (0, 1));
    assert_eq!((jevs.labelled_right, jevs.labelled), (1, 2));
    assert_eq!(jevs.writers.get("jev"), Some(&2));
    assert_eq!(jevs.writers.get("claude"), Some(&1));
    assert_eq!(theirs.answerer, "learned/turn_judge@1");
    assert_eq!(jevs.claude.0, Agreed { right: 0, total: 1 });
    assert_eq!(theirs.events.0, Agreed { right: 1, total: 1 });
    assert_eq!(theirs.claude.0, Agreed::default());
    assert_eq!((theirs.checked_right, theirs.checked), (1, 1));
    env.finish().await
}

#[tokio::test]
async fn no_score_counts_a_label_our_own_model_wrote() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let store = crate::llm::decisions::store(&env.handle);
    let by_itself = env.record(NewRecord::new("thread_pick", "sent")).await?;
    label(&env, by_itself, "right", "our_model").await?;
    let by_both = env.record(NewRecord::new("thread_pick", "sent")).await?;
    label(&env, by_both, "wrong", "claude").await?;
    label(&env, by_both, "right", "our_model").await?;

    let since = Utc::now() - chrono::Duration::days(1);
    let labelled = store.labelled_decisions(since).await?;
    let rights: Vec<bool> = labelled.iter().map(|l| l.is_right).collect();
    assert_eq!(rights, [false]);
    let counts = store.decision_point_counts(since).await?;
    assert_eq!((counts[0].labelled, counts[0].labelled_last_7d), (1, 1));
    let weekly = store.weekly_answers(&weeks_until(Utc::now())).await?;
    let week = &weekly[0];
    assert_eq!((week.checked_right, week.checked), (0, 1));
    assert_eq!((week.labelled_right, week.labelled), (0, 1));
    assert_eq!(
        week.writers.0,
        BTreeMap::from([("claude".to_owned(), 1), ("our_model".to_owned(), 2)])
    );
    env.finish().await
}

#[tokio::test]
async fn the_operators_label_counts_before_a_models_whenever_it_was_written() -> anyhow::Result<()>
{
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let store = crate::llm::decisions::store(&env.handle);
    let operator_last = env.record(NewRecord::new("turn_judge", "sent")).await?;
    label(&env, operator_last, "right", "claude").await?;
    label(&env, operator_last, "wrong", "operator").await?;
    let operator_first = env.record(NewRecord::new("turn_judge", "sent")).await?;
    label(&env, operator_first, "wrong", "operator").await?;
    label(&env, operator_first, "right", "claude").await?;

    let labelled = store
        .labelled_decisions(Utc::now() - chrono::Duration::days(1))
        .await?;
    let rights: Vec<bool> = labelled.iter().map(|l| l.is_right).collect();
    assert_eq!(rights, [false, false]);
    let weekly = store.weekly_answers(&weeks_until(Utc::now())).await?;
    assert_eq!((weekly[0].checked_right, weekly[0].checked), (0, 2));
    env.finish().await
}

#[tokio::test]
async fn labels_of_unsure_turns_stay_out_of_the_points_rate_and_have_their_own()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let store = crate::llm::decisions::store(&env.handle);
    let unsure = env.record(NewRecord::new("turn_judge", "sent")).await?;
    label(&env, unsure, "wrong", "unsure").await?;
    let both = env.record(NewRecord::new("turn_judge", "sent")).await?;
    label(&env, both, "wrong", "unsure").await?;
    label(&env, both, "right", "claude").await?;

    let since = Utc::now() - chrono::Duration::days(1);
    let labelled = store.labelled_decisions(since).await?;
    assert_eq!(labelled.len(), 1);
    assert!(labelled[0].is_right);
    let counts = store.decision_point_counts(since).await?;
    assert_eq!((counts[0].labelled, counts[0].labelled_last_7d), (1, 1));
    let weekly = store.weekly_answers(&weeks_until(Utc::now())).await?;
    let week = &weekly[0];
    assert_eq!((week.checked_right, week.checked), (1, 1));
    assert_eq!((week.unsure_right, week.unsure), (0, 2));
    assert_eq!(week.writers.get("claude"), Some(&1));
    env.finish().await
}

#[tokio::test]
async fn a_source_that_can_only_say_one_thing_stays_out_of_the_points_rate() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let store = crate::llm::decisions::store(&env.handle);
    for given in [
        vec![("message_anchor", "right")],
        vec![("thread_kept_moving", "wrong")],
        vec![("lesson_operator_verdict", "right")],
        vec![("lesson_operator_verdict", "wrong")],
        vec![("operator_merge", "wrong")],
        vec![("second_answer", "right")],
        vec![("message_anchor", "right"), ("second_answer", "wrong")],
        vec![
            ("lesson_operator_verdict", "right"),
            ("second_answer", "wrong"),
        ],
    ] {
        let record = env.record(NewRecord::new("prod_detect", "sent")).await?;
        for (source, label) in given {
            store
                .insert_decision_outcome(record, label, source, &json!({}))
                .await?;
        }
    }

    let weekly = store.weekly_answers(&weeks_until(Utc::now())).await?;
    let week = &weekly[0];
    assert_eq!((weekly.len(), week.calls), (1, 8));
    assert_eq!((week.checked_right, week.checked), (1, 3));
    assert_eq!((week.labelled_right, week.labelled), (1, 3));
    assert_eq!(week.writers.0, BTreeMap::from([("claude".to_owned(), 3)]));
    assert_eq!((week.unsure_right, week.unsure), (0, 0));
    assert_eq!(week.claude.0, Agreed { right: 1, total: 3 });
    assert_eq!(week.events.0, Agreed { right: 2, total: 3 });

    let since = Utc::now() - chrono::Duration::days(1);
    let mut rights: Vec<bool> = store
        .labelled_decisions(since)
        .await?
        .iter()
        .map(|labelled| labelled.is_right)
        .collect();
    rights.sort_unstable();
    assert_eq!(rights, [false, false, true]);
    assert_eq!(store.decision_point_counts(since).await?[0].labelled, 3);
    env.finish().await
}

#[tokio::test]
async fn labels_about_the_operator_from_a_session_a_program_drives_count_in_no_score()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let store = crate::llm::decisions::store(&env.handle);
    for point in ["turn_judge", "lesson_supply"] {
        let mut asked = NewRecord::new(point, "sent");
        asked.session_id = Some(env.session_id);
        let record = env.record(asked).await?;
        label(&env, record, "right", "claude").await?;
    }
    let since = Utc::now() - chrono::Duration::days(1);
    let scored = async || -> anyhow::Result<(Vec<String>, i64)> {
        let labelled = store.labelled_decisions(since).await?;
        let points = labelled.into_iter().map(|label| label.point).collect();
        let weekly = store.weekly_answers(&weeks_until(Utc::now())).await?;
        Ok((points, weekly.iter().map(|week| week.labelled).sum()))
    };
    let mut both = scored().await?;
    both.0.sort_unstable();
    let points = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
    assert_eq!(both, (points(&["lesson_supply", "turn_judge"]), 2));
    sqlx::query("UPDATE sessions.sessions SET cwd = '/tmp/claude-1000/s/1/try' WHERE id = $1")
        .bind(env.session_id)
        .execute(env.handle.pool())
        .await?;
    assert_eq!(scored().await?, (points(&["lesson_supply"]), 1));
    env.finish().await
}
