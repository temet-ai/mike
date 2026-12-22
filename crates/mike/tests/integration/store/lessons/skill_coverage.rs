use chrono::NaiveDate;
use mike::store::persistence::lessons::skill_review_writes::{InstallReport, ReportedInstall};
use mike::store::persistence::lessons_repo::LessonsPersist as _;
use uuid::Uuid;

use super::skill_drafts::{Fixture, fixture};

async fn report_install(
    fx: &Fixture,
    folder: &str,
    watermark: i64,
    retired: bool,
) -> anyhow::Result<()> {
    let project_uuid: Uuid =
        sqlx::query_scalar("SELECT project_uuid FROM projects.projects WHERE id = $1")
            .bind(fx.project_id)
            .fetch_one(fx.handle.pool())
            .await?;
    let day = NaiveDate::from_ymd_opt(2026, 10, 15)
        .ok_or_else(|| anyhow::anyhow!("fixture date must be valid"))?;
    let installs = [ReportedInstall {
        project_uuid,
        folder: folder.to_owned(),
        path: format!("/tmp/skill-drafts/.claude/skills/{folder}/SKILL.md"),
        draft_id: None,
        lesson_watermark: watermark,
        first_written: day,
        retired_at: retired.then_some(day),
        retired_reason: retired.then(|| "unloaded".to_owned()),
    }];
    fx.handle
        .lessons()
        .record_skill_installs(InstallReport {
            machine_uuid: Uuid::from_u128(7),
            installs: &installs,
        })
        .await?;
    Ok(())
}

async fn open_skill(fx: &Fixture, folder: &str, loads: i32) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.skill_live_outcomes
             (project_id, folder, first_shipped_on, window_start, window_end, loads, load_sessions,
              loaded_turns, judged_turns, corrected_turns, base_judged_turns, base_corrected_turns)
         VALUES ($1, $2, '2026-10-15', '2026-10-15', '2026-10-29', $3, $3, 0, 0, 0, 0, 0)",
    )
    .bind(fx.project_id)
    .bind(folder)
    .bind(loads)
    .execute(fx.handle.pool())
    .await?;
    Ok(())
}

async fn decide(fx: &Fixture, lesson: i64, decision: &str) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.lesson_placement_reviews (lesson_id, decision, decided_at)
         VALUES ($1, $2, now())",
    )
    .bind(lesson)
    .bind(decision)
    .execute(fx.handle.pool())
    .await?;
    Ok(())
}

async fn withheld(fx: &Fixture) -> anyhow::Result<Vec<i64>> {
    Ok(fx
        .handle
        .lessons()
        .list_topic_lessons_withheld_from_content()
        .await?)
}

async fn place(fx: &Fixture, lesson: i64, placement: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.lessons
            SET placement_id = (SELECT id FROM memory.lesson_placements WHERE code = $2),
                placed_at = now()
          WHERE id = $1",
    )
    .bind(lesson)
    .bind(placement)
    .execute(fx.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn lesson_in_an_opened_skill_is_withheld_and_a_newer_one_is_not() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let covered = fx.daily_lesson("Run migrate-check first.").await?;
    report_install(&fx, "database-migrations", covered, false).await?;
    open_skill(&fx, "database-migrations", 1).await?;
    let newer = fx
        .daily_lesson("Commit migrations with their code.")
        .await?;

    let held = withheld(&fx).await?;
    assert!(held.contains(&covered), "withheld: {held:?}");
    assert!(!held.contains(&newer), "withheld: {held:?}");
    fx.finish().await
}

#[tokio::test]
async fn lesson_whose_skill_nobody_opened_is_sent() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let lesson = fx.daily_lesson("Run migrate-check first.").await?;
    report_install(&fx, "database-migrations", lesson, false).await?;
    assert!(!withheld(&fx).await?.contains(&lesson), "never measured");

    open_skill(&fx, "database-migrations", 0).await?;
    assert!(!withheld(&fx).await?.contains(&lesson), "never opened");
    fx.finish().await
}

#[tokio::test]
async fn lesson_whose_skill_is_retired_or_missing_is_not_withheld() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let lesson = fx.daily_lesson("Run migrate-check first.").await?;
    open_skill(&fx, "database-migrations", 3).await?;
    assert!(!withheld(&fx).await?.contains(&lesson), "none installed");

    report_install(&fx, "database-migrations", lesson, true).await?;
    assert!(!withheld(&fx).await?.contains(&lesson), "retired");

    report_install(&fx, "another-topic", lesson, false).await?;
    open_skill(&fx, "another-topic", 3).await?;
    assert!(!withheld(&fx).await?.contains(&lesson), "another folder");
    fx.finish().await
}

#[tokio::test]
async fn placement_decides_whether_an_opened_skill_carries_the_lesson() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let in_skill = fx.daily_lesson("Run migrate-check first.").await?;
    let memory = fx
        .daily_lesson("Migrations are applied at startup.")
        .await?;
    let covered = fx.daily_lesson("Migrations have a version.").await?;
    place(&fx, memory, "memory").await?;
    place(&fx, covered, "nowhere").await?;
    report_install(&fx, "database-migrations", covered, false).await?;
    open_skill(&fx, "database-migrations", 2).await?;

    let held = withheld(&fx).await?;
    assert!(held.contains(&in_skill), "withheld: {held:?}");
    assert!(!held.contains(&memory), "withheld: {held:?}");
    assert!(held.contains(&covered), "withheld: {held:?}");
    fx.finish().await
}

#[tokio::test]
async fn lesson_filed_as_a_rule_or_for_an_agent_is_sent_until_it_is_accepted_as_written()
-> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    for placement in ["rule", "agent"] {
        let open = fx
            .daily_lesson(&format!("Never edit an applied migration ({placement})."))
            .await?;
        let declined = fx
            .daily_lesson(&format!("Name a migration by its effect ({placement})."))
            .await?;
        let written = fx
            .daily_lesson(&format!("Keep one table per migration ({placement})."))
            .await?;
        for lesson in [open, declined, written] {
            place(&fx, lesson, placement).await?;
        }
        decide(&fx, declined, "declined").await?;
        decide(&fx, written, "accepted").await?;

        let held = withheld(&fx).await?;
        assert!(!held.contains(&open), "{placement}, open: {held:?}");
        assert!(!held.contains(&declined), "{placement}, declined: {held:?}");
        assert!(held.contains(&written), "{placement}, accepted: {held:?}");
    }
    fx.finish().await
}
