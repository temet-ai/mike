use serde_json::json;

use super::page_db_tests::{Model, World, page, settled};

const ONE_WAY: [f32; 4] = [1.0, 0.0, 0.0, 0.0];
const ANOTHER: [f32; 4] = [0.65, 0.76, 0.0, 0.0];
const A_THIRD: [f32; 4] = [0.65, 0.0, 0.76, 0.0];

async fn go_ahead(
    world: &World,
    days_ago: i32,
    said_before: &str,
    words: &str,
) -> anyhow::Result<()> {
    world.says("ferry", days_ago, words, ONE_WAY).await?;
    world
        .change(
            "WITH said AS (
                 UPDATE memory.operator_turns SET opened_by = 'operator'
                  WHERE user_prompt = $1
              RETURNING session_id, project_id, start_request_id, created_at),
             typed AS (
                 UPDATE sessions.sessions s SET kind = 'interactive'
                   FROM said WHERE s.id = said.session_id)
             INSERT INTO memory.operator_turns (
                 session_id, project_id, start_request_id, end_request_id,
                 created_at, user_prompt, final_assistant_text)
             SELECT session_id, project_id, start_request_id, start_request_id,
                    created_at - interval '5 minutes', 'draw it', $2
               FROM said",
            &[words, said_before],
        )
        .await
}

#[tokio::test]
async fn go_aheads_to_one_question_are_one_group_under_what_they_answered() -> anyhow::Result<()> {
    let Some(world) = World::without_messages(Model::default()).await? else {
        return Ok(());
    };
    go_ahead(
        &world,
        20,
        "The chart is drawn. Shall I publish it?",
        "do it",
    )
    .await?;
    go_ahead(&world, 12, "All is checked. Shall I publish it?", "yes").await?;
    go_ahead(
        &world,
        3,
        "The timetable is ready. Shall I publish it?",
        "yes please, go ahead and publish it",
    )
    .await?;

    page(&world.state, 12).await?;
    settled(&world.state).await;
    let shown = page(&world.state, 12).await?;
    let (named, all) = world.turns_named().await?;
    world.close().await?;

    assert_eq!(all, 6, "three go-aheads and the three turns they answer");
    assert_eq!(named, all);
    assert_eq!(shown["turns"], 3);
    assert_eq!(shown["groups"][0]["n"], 3);
    assert_eq!(
        shown["groups"][0]["items"][2]["said_before"],
        "The timetable is ready. Shall I publish it?"
    );
    Ok(())
}

#[tokio::test]
async fn messages_in_other_words_the_model_calls_the_same_are_one_group() -> anyhow::Result<()> {
    let Some(world) = World::without_messages(Model::default()).await? else {
        return Ok(());
    };
    world
        .says("harbour", 20, "put the tide table next to the map", ONE_WAY)
        .await?;
    world
        .says(
            "ferry",
            12,
            "why must I scroll to see when it is high water",
            ANOTHER,
        )
        .await?;
    world
        .says(
            "ferry",
            3,
            "high and low water belong beside the chart",
            A_THIRD,
        )
        .await?;

    page(&world.state, 12).await?;
    settled(&world.state).await;
    let shown = page(&world.state, 12).await?;
    world.close().await?;

    assert_eq!(shown["groups"][0]["n"], 3);
    Ok(())
}

async fn eight_messages_near_a_ninth(world: &World) -> anyhow::Result<()> {
    world
        .says("harbour", 30, "list the boats by their length", ONE_WAY)
        .await?;
    for n in 0..8 {
        let mut aside = [0.8, 0.0, 0.0, 0.0];
        aside[1 + n % 3] = if n < 4 { 0.6 } else { -0.6 };
        let text = format!("longest boat first, asked in way {n}");
        world.says("ferry", 20 - n as i32, &text, aside).await?;
    }
    Ok(())
}

#[tokio::test]
async fn call_that_fails_costs_no_other_pair_its_answer() -> anyhow::Result<()> {
    let Some(world) = World::without_messages(Model {
        fails_on: Some("asked in way 0"),
        ..Model::default()
    })
    .await?
    else {
        return Ok(());
    };
    eight_messages_near_a_ninth(&world).await?;

    page(&world.state, 12).await?;
    settled(&world.state).await;
    let (kept, _) = world.answers_kept().await?;
    world.close().await?;

    assert!(kept >= 3, "{kept} answers were kept");
    Ok(())
}

#[tokio::test]
async fn call_that_cannot_be_counted_is_the_last_of_its_renewal() -> anyhow::Result<()> {
    let Some(world) = World::without_messages(Model::default()).await? else {
        return Ok(());
    };
    eight_messages_near_a_ninth(&world).await?;
    let no_records = "CREATE RULE no_records AS ON INSERT TO decisions.records DO INSTEAD NOTHING";
    world.change(no_records, &[]).await?;

    page(&world.state, 12).await?;
    settled(&world.state).await;
    let calls = world.model_calls().await;
    let (kept, _) = world.answers_kept().await?;
    world.close().await?;

    assert_eq!((calls, kept), (1, 5));
    Ok(())
}

#[tokio::test]
async fn days_calls_once_spent_leave_the_rest_for_the_next_day() -> anyhow::Result<()> {
    let Some(world) = World::without_messages(Model::default()).await? else {
        return Ok(());
    };
    world
        .state
        .in_force
        .set_shared_for_tests("repeats.calls_per_day", json!(1));
    eight_messages_near_a_ninth(&world).await?;

    let mut calls = Vec::new();
    for is_next_day in [false, false, true] {
        world.last_result_ages_by_two_days().await?;
        if is_next_day {
            let sql = "UPDATE decisions.records SET created_at = created_at - interval '1 day'";
            world.change(sql, &[]).await?;
        }
        page(&world.state, 12).await?;
        settled(&world.state).await;
        calls.push(world.model_calls().await);
    }
    world.close().await?;

    assert_eq!(calls, [1, 1, 2]);
    Ok(())
}
