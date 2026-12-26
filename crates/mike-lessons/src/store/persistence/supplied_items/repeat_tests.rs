use super::tests::{Fixture, lesson};
use super::{CarriedCard, Placement, SuppliedLesson};
use crate::lesson_cache::assignment::SentBy;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

const CARD: &str = "cccccccccccc";

fn copies_of_the_card(copies: i32) -> CarriedCard {
    CarriedCard {
        hash: CARD.to_owned(),
        copies,
        added_by_proxy: false,
    }
}

async fn cards(f: &Fixture, request: usize, copies: i32, continues: bool) -> anyhow::Result<u64> {
    let placement = Placement {
        continues,
        ..Placement::default()
    };
    let carried = [copies_of_the_card(copies)];
    Ok(f.handle
        .lessons()
        .record_supplied_cards(f.requests[request], f.session, &carried, placement)
        .await?)
}

#[tokio::test]
async fn supply_hold_repeated_client_lesson_is_recorded_once_per_supply() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let given = |supplies: i32| SuppliedLesson {
        supplies: Some(supplies),
        sent_by: SentBy::NoDecision,
        as_sent: None,
        ..lesson(f.lessons[0], "tether", Some(0.5))
    };
    let mut written = Vec::new();
    for (request, supplies) in [(0, 1), (1, 1), (1, 2), (2, 2)] {
        let rows = f
            .handle
            .lessons()
            .record_supplied_lessons(
                f.requests[request],
                f.session,
                &[given(supplies)],
                Placement::default(),
            )
            .await?;
        written.push(rows);
    }
    assert_eq!(written, [1, 0, 1, 0]);
    Ok(())
}

#[tokio::test]
async fn supply_hold_repeated_client_card_in_a_whole_body_is_recorded_once_per_supply()
-> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    f.keeper_supply(CARD, "tether").await?;
    assert_eq!(cards(&f, 0, 1, false).await?, 1);
    assert_eq!(cards(&f, 1, 1, false).await?, 0);
    f.keeper_supply(CARD, "tether").await?;
    assert_eq!(
        cards(&f, 1, 1, false).await?,
        0,
        "the body has no second copy"
    );
    assert_eq!(cards(&f, 1, 2, false).await?, 1);
    assert_eq!(cards(&f, 2, 2, false).await?, 0);
    Ok(())
}

#[tokio::test]
async fn supply_hold_repeated_client_card_on_a_continued_thread_is_recorded_once_per_supply()
-> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    f.keeper_supply(CARD, "mod").await?;
    assert_eq!(cards(&f, 0, 1, true).await?, 1);
    assert_eq!(cards(&f, 1, 1, true).await?, 0, "the card was given once");
    f.keeper_supply(CARD, "mod").await?;
    assert_eq!(cards(&f, 2, 1, true).await?, 1);
    Ok(())
}
