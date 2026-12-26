use uuid::Uuid;

use super::{AsSent, SuppliedLesson};
use crate::lesson_cache::assignment::{Assignment, SentBy};
use crate::lesson_cache::{Choice, ChosenBy};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::{Fixture, lesson};

const WORDS: &str = "Run the narrow test first";

type Stored = (
    String,
    Option<i32>,
    Option<String>,
    Option<f64>,
    Option<bool>,
    bool,
);

async fn stored(f: &Fixture, at: usize, sent: SuppliedLesson) -> anyhow::Result<Stored> {
    let sent = SuppliedLesson {
        lesson_id: f.lessons[0],
        supplies: Some(9),
        ..sent
    };
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[at], f.session, &[sent], Default::default())
        .await?;
    Ok(sqlx::query_as(
        "SELECT item_text, lesson_revision, given_at, chance, decision_known,
                decision_attempt IS NOT NULL
           FROM memory.supplied_items WHERE request_id = $1",
    )
    .bind(f.requests[at])
    .fetch_one(f.handle.pool())
    .await?)
}

fn sent(text: &str, at_step: bool, rule: ChosenBy) -> SuppliedLesson {
    SuppliedLesson {
        choice: Some(Choice {
            rule,
            revision: Some(1),
            ..Choice::TEXT
        }),
        sent_by: SentBy::Decision(Assignment {
            attempt: Uuid::new_v4(),
            chance: 0.05,
        }),
        as_sent: Some(AsSent {
            text: text.to_owned(),
            revision: None,
            at_step,
        }),
        ..lesson(0, "tether", None)
    }
}

fn row(text: &str, place: &str) -> (String, Option<i32>, Option<String>) {
    let revision = (text == WORDS).then_some(1);
    (text.to_owned(), revision, Some(place.to_owned()))
}

#[tokio::test]
async fn a_supply_of_one_decision_keeps_its_words_revision_and_chance() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let cases = [
        (false, ChosenBy::Text, "prompt"),
        (true, ChosenBy::Step, "step"),
    ];
    for (at, (at_step, rule, place)) in cases.into_iter().enumerate() {
        let (text, revision, given_at) = row(WORDS, place);
        assert_eq!(
            stored(&f, at, sent("Run  the narrow test first ", at_step, rule)).await?,
            (
                "Run  the narrow test first ".to_owned(),
                revision,
                given_at,
                Some(0.05),
                Some(true),
                true
            ),
            "{text}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn a_supply_whose_decision_is_not_certain_has_no_chance() -> anyhow::Result<()> {
    let old_words = "Run the narrow test before the wide one";
    let f = Fixture::shared().await?;
    let cases = [
        (old_words, false, ChosenBy::Text, "prompt"),
        (WORDS, true, ChosenBy::Text, "step"),
        (WORDS, false, ChosenBy::Step, "prompt"),
    ];
    for (at, (text, at_step, rule, place)) in cases.into_iter().enumerate() {
        let (text, revision, given_at) = row(text, place);
        assert_eq!(
            stored(&f, at, sent(&text, at_step, rule)).await?,
            (text, revision, given_at, None, Some(false), true)
        );
    }
    Ok(())
}

#[tokio::test]
async fn a_supply_without_a_decision_is_certain_and_an_unclear_one_is_not() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let cases = [(SentBy::NoDecision, Some(1.0)), (SentBy::Unclear, None)];
    for (at, (sent_by, chance)) in cases.into_iter().enumerate() {
        let supplied = SuppliedLesson {
            sent_by,
            ..sent(WORDS, false, ChosenBy::Text)
        };
        let (_, _, _, held, known, has_attempt) = stored(&f, at, supplied).await?;
        assert_eq!((held, known, has_attempt), (chance, Some(false), false));
    }
    Ok(())
}
