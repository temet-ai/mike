use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use serde_json::{Value, json};

use super::reads::WeeklyInterjections;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};
use crate::wire::genuine::PromptAuthor;

struct Fixture {
    db: TestDbHandle,
    handle: PersistHandle,
    project: i64,
}

impl Fixture {
    async fn new() -> anyhow::Result<Option<Self>> {
        let Some(db) = acquire_ephemeral_db().await? else {
            return Ok(None);
        };
        let handle = db.persist().await?;
        let project = seed_project(handle.pool(), "/srv/interjections").await?;
        Ok(Some(Self {
            db,
            handle,
            project,
        }))
    }

    async fn session(
        &self,
        launcher: &str,
        launched_for: Value,
        first_seen: DateTime<Utc>,
    ) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO sessions.sessions
                    (session_uuid, project_id, first_seen, last_seen, launcher, launcher_rule,
                     launched_for)
             VALUES (gen_random_uuid(), $1, $2, $2, $3, 'temet_cwd', $4) RETURNING id",
        )
        .bind(self.project)
        .bind(first_seen)
        .bind(launcher)
        .bind(launched_for)
        .fetch_one(self.handle.pool())
        .await?)
    }

    async fn prompt(
        &self,
        session: i64,
        (opened_by, text): (&str, &str),
        at: DateTime<Utc>,
    ) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "WITH asked AS (
                 INSERT INTO requests.requests (
                     session_id, project_id, method_id, path, is_streaming, message_count,
                     is_tool_loop, status_id, params, last_user_message, human_prompt,
                     turn_type_id, turn_origin_id, created_at, completed_at)
                 SELECT $1, $2, rm.id, '/v1/messages', true, 1, false, rs.id, '{}', $3, $3,
                        rtt.id, rto.id, $5, $5
                   FROM requests.methods rm, requests.statuses rs, requests.turn_types rtt,
                        requests.turn_origins rto
                  WHERE rm.code = 'POST' AND rs.code = 'complete' AND rtt.code = 'user_prompt'
                    AND rto.code = 'primary'
                 RETURNING id)
             INSERT INTO memory.operator_turns
                    (session_id, project_id, start_request_id, end_request_id, outcome_id,
                     classified_at, opened_by, created_at, closed_at)
             SELECT $1, $2, asked.id, asked.id, o.id, now(), $4, $5, now()
               FROM asked, memory.turn_outcomes o WHERE o.code = 'unknown'
             RETURNING start_request_id",
        )
        .bind(session)
        .bind(self.project)
        .bind(text)
        .bind(opened_by)
        .bind(at)
        .fetch_one(self.handle.pool())
        .await?)
    }

    async fn interject(
        &self,
        session: i64,
        kind: Option<&str>,
        at: DateTime<Utc>,
    ) -> anyhow::Result<()> {
        let request = self.prompt(session, ("operator", "why?"), at).await?;
        let dossier = self.handle.dossier();
        dossier.record_interjection(request, "why?").await?;
        if let Some(kind) = kind {
            dossier.set_interjection_kind(request, kind, 0.9).await?;
        }
        Ok(())
    }
}

fn day(day: u32) -> anyhow::Result<DateTime<Utc>> {
    Utc.with_ymd_and_hms(2026, 12, day, 12, 0, 0)
        .single()
        .ok_or_else(|| anyhow::anyhow!("no such day"))
}

type Row = (String, Option<String>, Option<f32>, DateTime<Utc>);

#[tokio::test]
async fn a_second_insert_for_one_prompt_keeps_the_first_row() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let said_at = day(3)?;
    let session = f.session("temet_work", json!({}), said_at).await?;
    let request = f.prompt(session, ("operator", "why?"), said_at).await?;
    let dossier = f.handle.dossier();
    assert!(dossier.record_interjection(request, "why?").await?);
    assert!(dossier.record_interjection(request, "other words").await?);
    let row = "SELECT text, kind, probability, created_at FROM memory.interjections";
    let waiting: Vec<Row> = sqlx::query_as(row).fetch_all(f.handle.pool()).await?;
    assert_eq!(waiting, vec![("why?".to_owned(), None, None, said_at)]);

    dossier
        .set_interjection_kind(request, "progress", 0.75)
        .await?;
    assert!(!dossier.record_interjection(request, "why?").await?);
    let answered: Vec<Row> = sqlx::query_as(row).fetch_all(f.handle.pool()).await?;
    assert_eq!(
        answered,
        vec![(
            "why?".to_owned(),
            Some("progress".to_owned()),
            Some(0.75),
            said_at
        )]
    );
    f.db.cleanup().await
}

#[tokio::test]
async fn a_turn_says_who_opened_it_and_whether_it_was_the_first() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let session = f.session("temet_work", json!({}), day(3)?).await?;
    let mut openings = Vec::new();
    for opened_by in ["launcher", "operator", "agent", "machine"] {
        let request = f.prompt(session, (opened_by, "text"), day(3)?).await?;
        let opening = f
            .handle
            .dossier()
            .turn_opening(request)
            .await?
            .ok_or_else(|| anyhow::anyhow!("the turn was not read"))?;
        openings.push((opening.author(), opening.first_of_session));
    }
    assert_eq!(
        openings,
        vec![
            (PromptAuthor::Launcher, true),
            (PromptAuthor::Person, false),
            (PromptAuthor::Peer, false),
            (PromptAuthor::Harness, false),
        ]
    );
    f.db.cleanup().await
}

#[tokio::test]
async fn weekly_counts_group_by_stage_and_kind_beside_the_sessions_started() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let reviewer = json!({"stage": "review", "role": "reviewer"});
    let first = f.session("temet_work", reviewer.clone(), day(1)?).await?;
    let second = f.session("temet_work", reviewer, day(4)?).await?;
    f.session("temet_work", json!({"role": "builder"}), day(4)?)
        .await?;
    let herdr = f
        .session("temet_herdr", json!({"stage": "plan-review"}), day(2)?)
        .await?;
    let person = f.session("person", json!({}), day(2)?).await?;
    f.interject(first, Some("stage_correction"), day(2)?)
        .await?;
    f.interject(second, Some("stage_correction"), day(6)?)
        .await?;
    f.interject(second, None, day(7)?).await?;
    f.interject(herdr, Some("progress"), day(2)?).await?;
    f.interject(person, Some("progress"), day(2)?).await?;

    let row = |week, launcher: &str, stage: &str, kind: &str, count, sessions| {
        anyhow::Ok(WeeklyInterjections {
            week: NaiveDate::parse_from_str(week, "%Y-%m-%d")?,
            launcher: launcher.to_owned(),
            stage: Some(stage.to_owned()),
            kind: kind.to_owned(),
            count,
            sessions,
        })
    };
    let dossier = f.handle.dossier();
    assert_eq!(
        dossier.weekly_interjections(None, None, None).await?,
        vec![
            row("2026-12-07", "temet_work", "reviewer", "unclassified", 1, 0)?,
            row("2026-11-30", "temet_herdr", "plan-review", "progress", 1, 1)?,
            row(
                "2026-11-30",
                "temet_work",
                "reviewer",
                "stage_correction",
                2,
                2
            )?,
        ]
    );
    assert_eq!(
        dossier
            .weekly_interjections(Some(day(3)?), Some(day(7)?), Some("temet_work"))
            .await?,
        vec![row(
            "2026-11-30",
            "temet_work",
            "reviewer",
            "stage_correction",
            1,
            2
        )?]
    );
    f.db.cleanup().await
}

#[tokio::test]
async fn past_interjections_leave_out_first_prompts_and_those_already_read() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let stage = f
        .session("temet_work", json!({"role": "reviewer"}), day(2)?)
        .await?;
    let person = f.session("person", json!({}), day(2)?).await?;
    f.prompt(stage, ("operator", "first"), day(2)?).await?;
    f.interject(stage, Some("progress"), day(3)?).await?;
    let old = f.prompt(stage, ("operator", "old"), day(3)?).await?;
    f.prompt(stage, ("launcher", "TemeT: go on"), day(4)?)
        .await?;
    let wanted = f.prompt(stage, ("operator", "why?"), day(5)?).await?;
    f.prompt(person, ("operator", "first"), day(5)?).await?;
    f.prompt(person, ("operator", "second"), day(5)?).await?;

    let dossier = f.handle.dossier();
    let from = day(5)? - Duration::hours(1);
    let past = dossier.past_interjections(from, 0, 10).await?;
    assert_eq!(past.len(), 1);
    assert_eq!((past[0].request_id, past[0].session_id), (wanted, stage));
    assert_eq!(past[0].prompt, "why?");
    assert_eq!(past[0].launcher.as_deref(), Some("temet_work"));
    let from = day(1)?;
    let first_page = dossier.past_interjections(from, 0, 1).await?;
    assert_eq!(first_page[0].request_id, old);
    let next = dossier.past_interjections(from, old, 10).await?;
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].request_id, wanted);
    f.db.cleanup().await
}

#[tokio::test]
async fn a_stored_kind_is_not_overwritten_by_a_later_answer() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let said_at = day(3)?;
    let session = f.session("temet_work", json!({}), said_at).await?;
    f.interject(session, Some("progress"), said_at).await?;
    let (request, _): (i64, i64) =
        sqlx::query_as("SELECT request_id, id FROM memory.interjections")
            .fetch_one(f.handle.pool())
            .await?;
    f.handle
        .dossier()
        .set_interjection_kind(request, "stage_correction", 0.7)
        .await?;
    let kept: Option<String> = sqlx::query_scalar("SELECT kind FROM memory.interjections")
        .fetch_one(f.handle.pool())
        .await?;
    assert_eq!(kept.as_deref(), Some("progress"));
    f.handle.pool().close().await;
    f.db.cleanup().await
}
