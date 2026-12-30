use chrono::{Duration, Utc};
use serde_json::{Value, json};

use super::*;
use crate::llm::decisions::learning::text_world::{AXIS, POINT, World, example};
use crate::llm::decisions::learning::training_set::lines;
use crate::llm::decisions::learning::{made_from, origin_read, origin_there, upsert_examples};

const OLD: Duration = Duration::days(90);

fn question() -> Value {
    json!({"type": "noul", "instructions": "Is it right?",
           "criteria": {"true": "It is.", "false": "It is not."}})
}

fn read_today(one: &Example) -> Option<NewExample> {
    let (item, body) = one.item_key.split_once('/')?;
    let mut found = example(&one.item_key, 1, one.decided_at);
    let asked = match body {
        "asked no more" => json!({"state": {}, "questions": {}}),
        "words not kept" => json!({}),
        _ => json!({"state": {"text": body}, "questions": {AXIS: question()}}),
    };
    if body == "another answer" {
        found.target = "false".to_owned();
    }
    found.ask = Some(made_from(asked, [origin_read("message", item, body)]));
    (body != "not found").then_some(found)
}

fn found_again() {
    install_gatherers(vec![Gatherer {
        points: &[POINT],
        gather: |_, wanted| {
            let since = earliest(wanted, POINT);
            let is_read = |one: &&Example| since.is_some_and(|since| since < one.decided_at);
            let found = wanted
                .iter()
                .filter(is_read)
                .filter_map(read_today)
                .collect();
            Box::pin(async move { Ok(found) })
        },
    }]);
}

async fn old_example(world: &World, body: &str, now_says: &str) -> anyhow::Result<()> {
    let (_, mail) = world.message(body).await?;
    let session = world.sessions[0];
    let mut one = example(&format!("{mail}/{now_says}"), session, Utc::now() - OLD);
    one.ask = Some(made_from(
        json!({"state": {"text": body}, "questions": {AXIS: question()}}),
        [origin_there("session", session)],
    ));
    assert_eq!(upsert_examples(&world.persist, &[one]).await?.added, 1);
    Ok(())
}

#[tokio::test]
async fn an_example_without_its_text_is_read_again_from_the_rows_it_came_from() -> anyhow::Result<()>
{
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    found_again();
    for said in [
        "kept words",
        "another answer",
        "asked no more",
        "words not kept",
        "not found",
    ] {
        old_example(&world, said, said).await?;
    }
    old_example(&world, "first words", "words that changed since").await?;
    assert!(world.texts().await?.is_empty());

    let mut written = Vec::new();
    let told = lines(&world.persist, Some(POINT), |line| {
        written.push((line.user, line.answer));
        Ok(())
    })
    .await?;
    let [(user, answer)] = &written[..] else {
        anyhow::bail!("one example has its text: {written:?}");
    };
    assert!(user.contains("kept words"), "{user}");
    assert_eq!(answer, "yes");
    let tally = told.tally(POINT, AXIS);
    assert_eq!(tally.written, 1);
    let left: Vec<(Why, usize)> = tally.left.into_iter().collect();
    assert_eq!(
        left,
        [
            (Why::Gone, 1),
            (Why::NoText, 2),
            (Why::ReadsDifferently, 1),
            (Why::NoQuestion, 1),
        ]
    );
    world.close().await
}
