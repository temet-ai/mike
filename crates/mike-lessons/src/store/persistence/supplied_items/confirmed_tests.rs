use super::Inserted;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::{Fixture, lesson};

#[test]
fn inserted_counts_only_what_a_client_carried() {
    let rows = [
        ("proxy".to_owned(), 40),
        ("tether".to_owned(), 25),
        ("mod".to_owned(), 10),
    ];
    assert_eq!(
        Inserted::of(&rows),
        Inserted {
            rows: 3,
            from_client: 2,
            client_bytes: 35
        }
    );
}

#[tokio::test]
async fn delivery_is_counted_once_and_only_for_lessons_a_request_carried() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let lessons = f.handle.lessons();
    let carried = [lesson(f.lessons[0], "tether", None)];
    for request in [f.requests[0], f.requests[0]] {
        let inserted = lessons
            .insert_supplied_lessons(request, f.session, &carried, Default::default())
            .await?;
        lessons.confirm_lesson_delivery(f.session, inserted).await?;
    }
    let by_proxy = lessons
        .insert_supplied_lessons(
            f.requests[1],
            f.session,
            &[lesson(f.lessons[1], "proxy", None)],
            Default::default(),
        )
        .await?;
    lessons.confirm_lesson_delivery(f.session, by_proxy).await?;

    let counted: (i32, i32, i64) = sqlx::query_as(
        "SELECT deliveries, lessons_delivered, bytes_delivered
           FROM memory.lesson_delivery_arms WHERE session_uuid = $1",
    )
    .bind(f.session)
    .fetch_one(f.handle.pool())
    .await?;
    let bytes = "Run the narrow test first".len() as i64;
    assert_eq!(counted, (1, 1, bytes));
    Ok(())
}
