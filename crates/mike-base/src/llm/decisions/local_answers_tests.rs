use chrono::Utc;
use serde_json::{Value, json};

use super::{LocalAnswer, LocalAnswerWeek};
use crate::llm::decisions::outcome_sync_support_tests::{Env, NewRecord};
use crate::llm::decisions::weekly::weeks_until;

const QUESTION: &str = "Was the turn corrected?";
const MODEL: &str = "small-1";

fn asked_by_operator() -> Value {
    json!({
        "operator_request": "Fix the tab",
        "assistant_turn_end": "Done.",
        "operator_next_message": "no, the other one",
        "next_message_repeats_the_request": false,
    })
}

async fn turn(env: &Env, state: Value, hours_ago: i32) -> anyhow::Result<i64> {
    let record = env.record(NewRecord::new("turn_judge", "sent")).await?;
    sqlx::query(
        "UPDATE decisions.records
            SET state = $2, created_at = now() - make_interval(hours => $3) WHERE id = $1",
    )
    .bind(record)
    .bind(state)
    .bind(hours_ago)
    .execute(env.handle.pool())
    .await?;
    Ok(record)
}

fn said(yes: bool) -> LocalAnswer {
    LocalAnswer::Said {
        yes,
        probability: if yes { 0.9 } else { 0.1 },
    }
}

#[tokio::test]
async fn waiting_turns_leave_out_the_answered_the_old_and_those_a_program_asked()
-> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let store = crate::llm::decisions::store(&env.handle);
    let newer = turn(&env, asked_by_operator(), 1).await?;
    let older = turn(&env, asked_by_operator(), 20).await?;
    let answered = turn(&env, asked_by_operator(), 2).await?;
    let unusable = turn(&env, asked_by_operator(), 2).await?;
    turn(&env, asked_by_operator(), 25).await?;
    let by_program =
        json!({"program_request": "a", "assistant_turn_end": "b", "program_next_message": "c"});
    turn(&env, by_program, 1).await?;
    let unanswered = json!({"operator_request": "a", "assistant_turn_end": "b"});
    turn(&env, unanswered, 1).await?;
    let error = LocalAnswer::Unusable {
        error: "HTTP 400".to_owned(),
    };
    store
        .insert_local_answer(answered, QUESTION, MODEL, &said(true), 80)
        .await?;
    store
        .insert_local_answer(unusable, QUESTION, MODEL, &error, 80)
        .await?;

    let waiting = store
        .turns_waiting_for_local_answer(QUESTION, MODEL, 40)
        .await?;
    let ids: Vec<i64> = waiting.iter().map(|turn| turn.record_id).collect();
    assert_eq!(ids, [older, newer]);
    assert_eq!(waiting[0].operator_next_message, "no, the other one");
    let first = store
        .turns_waiting_for_local_answer(QUESTION, MODEL, 1)
        .await?;
    assert_eq!(first.len(), 1);
    let other_model = store
        .turns_waiting_for_local_answer(QUESTION, "small-2", 40)
        .await?;
    assert_eq!(other_model.len(), 4);
    env.finish().await
}

struct Seen {
    jev: &'static str,
    local: Option<bool>,
    local_decided: bool,
    labels: Vec<(&'static str, Value)>,
}

async fn seen(env: &Env, given: Seen) -> anyhow::Result<()> {
    let store = crate::llm::decisions::store(&env.handle);
    let verdict = json!({"reaction": given.jev});
    let record = env
        .record(NewRecord::new("turn_judge", "sent").verdict(verdict))
        .await?;
    sqlx::query("UPDATE decisions.records SET latency_ms = 500 WHERE id = $1")
        .bind(record)
        .execute(env.handle.pool())
        .await?;
    if given.local_decided {
        sqlx::query(
            "UPDATE decisions.records
                SET composed = composed || jsonb_build_object('live',
                        jsonb_build_object('reaction', 'corrected', 'corrected_by', $2::text))
              WHERE id = $1",
        )
        .bind(record)
        .bind(MODEL)
        .execute(env.handle.pool())
        .await?;
    }
    store
        .insert_local_answer(record, QUESTION, "small-0", &said(true), 70)
        .await?;
    if let Some(yes) = given.local {
        store
            .insert_local_answer(record, QUESTION, MODEL, &said(yes), 90)
            .await?;
    }
    for (source, evidence) in given.labels {
        store
            .insert_decision_outcome(record, "right", source, &evidence)
            .await?;
    }
    Ok(())
}

#[tokio::test]
async fn a_week_counts_jev_and_the_local_model_on_the_same_turns() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let corrected = json!({"reaction": "corrected"});
    let accepted = json!({"reaction": "accepted"});
    let turns = [
        Seen {
            jev: "corrected",
            local: None,
            local_decided: false,
            labels: vec![("second_answer", corrected.clone())],
        },
        Seen {
            jev: "accepted",
            local: Some(true),
            local_decided: true,
            labels: vec![
                ("second_answer", accepted.clone()),
                ("operator_gold_axes", json!({"gold_reaction": "corrected"})),
            ],
        },
        Seen {
            jev: "corrected",
            local: Some(false),
            local_decided: false,
            labels: vec![
                ("second_answer", corrected.clone()),
                (
                    "operator_gold_axes",
                    json!({"gold_reaction": null, "gold_delivery": "none"}),
                ),
            ],
        },
        Seen {
            jev: "redirected",
            local: Some(true),
            local_decided: false,
            labels: vec![
                ("second_answer", accepted),
                ("sonnet_rejudge", corrected.clone()),
            ],
        },
        Seen {
            jev: "accepted",
            local: Some(true),
            local_decided: false,
            labels: vec![("second_answer", json!({"answers": {}}))],
        },
    ];
    for given in turns {
        seen(&env, given).await?;
    }

    let weeks = weeks_until(Utc::now());
    let found = crate::llm::decisions::store(&env.handle)
        .weekly_local_answers(&weeks)
        .await?;

    let row = |answerer: &str, latency: f64, decided: i64, right: (i64, i64)| LocalAnswerWeek {
        point: "turn_judge".to_owned(),
        answerer: answerer.to_owned(),
        week: weeks[7],
        answered: 4,
        decided,
        latency_p50_ms: Some(latency),
        checked: 3,
        checked_right: right.0,
        unsure: 1,
        unsure_right: right.1,
    };
    assert_eq!(
        found,
        [row("jev", 500.0, 3, (2, 0)), row(MODEL, 90.0, 1, (1, 1))]
    );
    env.finish().await
}
