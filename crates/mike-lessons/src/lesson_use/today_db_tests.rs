use super::*;
use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;

#[tokio::test]
async fn a_supplied_lesson_is_asked_about_as_it_is_today() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    let lesson = f.lesson("Run `scripts/cx` for every build").await?;
    let applied = f.received(lesson, 3, "applied").await?;
    let used = f.received(lesson, 4, "used").await?;
    sqlx::query("UPDATE memory.operator_turns SET user_prompt = 'build it'")
        .execute(f.handle.pool())
        .await?;
    let evidence = f.rebuilt().await?;
    let shown = shown_by_receipts(&f.handle, &evidence).await?;
    assert!(shown[&applied].came_up_by_itself && !shown[&used].came_up_by_itself);
    assert_eq!(shown[&applied].moment_came, None);

    let rows = as_asked_today(&evidence, &shown, f.database_now().await?);
    let asked: Vec<(String, Option<Value>)> = rows
        .into_iter()
        .map(|row| {
            (
                row.item_key,
                row.ask.and_then(|ask| ask.get(THIS_QUESTION).cloned()),
            )
        })
        .collect();
    let of = |item: i64, question: Option<String>| {
        (format!("supplied_item:{item}"), question.map(Value::from))
    };
    assert_eq!(
        asked,
        [
            of(applied, Some(key(lesson))),
            of(used, None),
            of(used, None)
        ]
    );
    f.db.cleanup().await
}
