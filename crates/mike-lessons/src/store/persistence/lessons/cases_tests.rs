use super::finish_checks::left_out;
use super::{Fixture, OTHER_SESSION, PROJECT, SESSION, create_test_lesson, fixture};
use crate::finish_checks::{CLOSE, LEAD};
use crate::store::persistence::lessons::cases::{CaseKind, LessonCases, MAX_CASES};
use crate::store::persistence::lessons_repo::LessonsPersist as _;

const FULL: &str = "Two things were missing: the guide still names the old button, and so does the \
                    picture on its second page.";

async fn back_with_find(fx: &Fixture, lesson: i64, check: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.lesson_proposal_evidence
             (lesson_id, finish_check_turn_id, operator_turn_id, model, reason)
         SELECT $1, t.id, p.id, 'test-model', 'the guide was left out'
           FROM memory.operator_turns t
           JOIN LATERAL (SELECT max(b.id) AS id FROM memory.operator_turns b
                          WHERE b.session_id = t.session_id
                            AND b.start_request_id < t.start_request_id) p ON true
          WHERE t.id = $2",
    )
    .bind(lesson)
    .bind(check)
    .execute(fx.handle.pool())
    .await?;
    Ok(())
}

async fn held_with(fx: &Fixture, check: i64, opening: &str, answer: &str) -> anyhow::Result<()> {
    sqlx::query(
        "WITH held AS (
             UPDATE requests.requests r SET last_user_message = $2
               FROM memory.operator_turns t
              WHERE t.id = $1 AND r.id = t.start_request_id
             RETURNING r.id)
         UPDATE responses.stream_blocks b SET content = $3
           FROM held WHERE b.request_id = held.id",
    )
    .bind(check)
    .bind(opening)
    .bind(answer)
    .execute(fx.handle.pool())
    .await?;
    Ok(())
}

async fn cases(fx: &Fixture, lesson: i64, limit: i64) -> anyhow::Result<LessonCases> {
    Ok(fx.handle.lessons().lesson_cases(lesson, limit).await?)
}

#[tokio::test]
async fn lesson_cases_gives_every_turn_whole_the_fullest_first() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let lesson = create_test_lesson(&fx, "Update the guide with the page.").await?;
    let (full, short) = (
        left_out(&fx, OTHER_SESSION).await?,
        left_out(&fx, SESSION).await?,
    );
    let opening = format!("{LEAD}\n\n1. Rename the button.\n2. Say where.\n\n{CLOSE}");
    held_with(&fx, full, &opening, FULL).await?;
    held_with(&fx, short, "no list", "Let me look.").await?;
    back_with_find(&fx, lesson, full).await?;
    back_with_find(&fx, lesson, short).await?;

    let all = cases(&fx, lesson, MAX_CASES).await?;
    assert_eq!(all.cases_left_out, 0);
    let shown: Vec<(CaseKind, i64, Option<&str>)> = all
        .cases
        .iter()
        .map(|case| (case.kind, case.turn_id, case.said.as_deref()))
        .collect();
    assert_eq!(shown[0], (CaseKind::Find, full, Some(FULL)));
    assert!(shown.contains(&(CaseKind::Find, short, Some("Let me look."))));
    assert!(shown.contains(&(
        CaseKind::Correction,
        fx.turn_id,
        Some("that broke the build")
    )));

    let first = &all.cases[0];
    assert_eq!(
        first.asks.as_deref(),
        Some("1. Rename the button.\n2. Say where.")
    );
    assert_eq!(first.answer.as_deref(), Some("Renamed."));
    assert_eq!(first.session_id.to_string(), OTHER_SESSION);
    assert_eq!(first.project_path.as_deref(), Some(PROJECT));

    let newest = cases(&fx, lesson, 1).await?;
    assert_eq!((newest.cases.len(), newest.cases_left_out), (1, 2));
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn lesson_cases_without_evidence_is_the_turn_the_lesson_names() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let lesson = create_test_lesson(&fx, "Say which pages changed.").await?;
    sqlx::query("DELETE FROM memory.lesson_proposal_evidence WHERE lesson_id = $1")
        .bind(lesson)
        .execute(fx.handle.pool())
        .await?;

    let found = cases(&fx, lesson, MAX_CASES).await?;
    assert_eq!(found.cases.len(), 1);
    assert_eq!(
        (found.cases[0].kind, found.cases[0].turn_id),
        (CaseKind::Turn, fx.turn_id)
    );
    assert_eq!(found.cases[0].said, None);
    assert_eq!(cases(&fx, 0, MAX_CASES).await?.cases, vec![]);
    fx.db.cleanup().await?;
    Ok(())
}
