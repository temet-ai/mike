use serde_json::json;

use super::page_db_tests::{Model, World, page, settled};

const ONE_WAY: [f32; 4] = [1.0, 0.0, 0.0, 0.0];
const ANOTHER: [f32; 4] = [0.65, 0.76, 0.0, 0.0];
const A_THIRD: [f32; 4] = [0.65, 0.0, 0.76, 0.0];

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
            world.calls_were_made_yesterday().await?;
        }
        page(&world.state, 12).await?;
        settled(&world.state).await;
        calls.push(world.model_calls().await);
    }
    world.close().await?;

    assert_eq!(calls, [1, 1, 2]);
    Ok(())
}
