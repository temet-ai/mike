use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use crate::dossier::build::{BuildConfig, build_sessions};
use crate::finish_checks::report::{FinishChecks, FinishChecksQuery, load};
use crate::finish_checks::{CLOSE, LEAD, closed_lately, record};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{
    TestDb, TestDbHandle, seed_final_answers, seed_project, seed_stop,
};

struct Fixture {
    db: TestDbHandle,
    persist: PersistHandle,
    project: i64,
    session: i64,
    now: DateTime<Utc>,
}

fn check(asks: &str) -> String {
    format!("<system-reminder>\n{LEAD}\n\n{asks}\n\n{CLOSE}\n</system-reminder>")
}

impl Fixture {
    async fn new() -> anyhow::Result<Option<Self>> {
        let Some(factory) = TestDb::bootstrap().await? else {
            return Ok(None);
        };
        let db = factory.acquire().await?;
        let persist = db.persist().await?;
        let project = seed_project(
            persist.pool(),
            &format!("/srv/finish-checks/{}", Uuid::new_v4()),
        )
        .await?;
        let session = sqlx::query_scalar(
            "INSERT INTO sessions.sessions (session_uuid, project_id, title, first_seen, last_seen)
             VALUES (gen_random_uuid(), $1, 'Rename the export button', now(), now())
             RETURNING id",
        )
        .bind(project)
        .fetch_one(persist.pool())
        .await?;
        Ok(Some(Self {
            db,
            persist,
            project,
            session,
            now: Utc::now(),
        }))
    }

    async fn turn(
        &self,
        opening: &str,
        answer: Option<&str>,
        days_ago: i64,
    ) -> anyhow::Result<i64> {
        let turn: i64 = sqlx::query_scalar(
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
                    (session_id, project_id, start_request_id, end_request_id, user_prompt,
                     final_assistant_text, created_at, closed_at)
             SELECT $1, $2, asked.id, asked.id, $3, $4, $5, $5 FROM asked
             RETURNING id",
        )
        .bind(self.session)
        .bind(self.project)
        .bind(opening)
        .bind(answer)
        .bind(self.now - Duration::days(days_ago))
        .fetch_one(self.persist.pool())
        .await?;
        sqlx::query(
            "WITH asked AS (
                 UPDATE requests.requests r SET operator_turn_id = t.id
                   FROM memory.operator_turns t WHERE t.id = $1 AND r.id = t.start_request_id
                 RETURNING r.id, r.session_id)
             INSERT INTO responses.stream_blocks (request_id, session_id, seq_ord, content,
                                                  byte_size, content_sha256, block_type_id)
             SELECT asked.id, asked.session_id, 0, $2, octet_length($2), repeat('a', 64), bt.id
               FROM asked, responses.stream_block_types bt
              WHERE bt.code = 'text' AND $2 IS NOT NULL",
        )
        .bind(turn)
        .bind(answer)
        .execute(self.persist.pool())
        .await?;
        seed_final_answers(self.persist.pool(), &[turn]).await?;
        Ok(turn)
    }

    async fn goes_on(&self, turn: i64, origin: &str, blocks: &[&str]) -> anyhow::Result<()> {
        let request: i64 = sqlx::query_scalar(
            "INSERT INTO requests.requests (
                 session_id, project_id, method_id, path, is_streaming, message_count,
                 is_tool_loop, status_id, params, last_user_message, human_prompt, turn_type_id,
                 turn_origin_id, operator_turn_id, created_at, completed_at)
             SELECT $1, $2, rm.id, '/v1/messages', true, 1, true, rs.id, '{}', '', '', rtt.id,
                    rto.id, $3, t.created_at, t.created_at
               FROM requests.methods rm, requests.statuses rs, requests.turn_types rtt,
                    requests.turn_origins rto, memory.operator_turns t
              WHERE rm.code = 'POST' AND rs.code = 'complete' AND rtt.code = 'user_prompt'
                AND rto.code = $4 AND t.id = $3
             RETURNING id",
        )
        .bind(self.session)
        .bind(self.project)
        .bind(turn)
        .bind(origin)
        .fetch_one(self.persist.pool())
        .await?;
        let blocks: Vec<String> = blocks.iter().map(|text| (*text).to_owned()).collect();
        sqlx::query(
            "INSERT INTO responses.stream_blocks (request_id, session_id, seq_ord, content,
                                                  byte_size, content_sha256, block_type_id)
             SELECT $1, $2, x.ord, x.text, octet_length(x.text), repeat('a', 64), bt.id
               FROM unnest($3::text[]) WITH ORDINALITY AS x(text, ord),
                    responses.stream_block_types bt
              WHERE bt.code = 'text'",
        )
        .bind(request)
        .bind(self.session)
        .bind(&blocks)
        .execute(self.persist.pool())
        .await?;
        seed_stop(self.persist.pool(), request, "end_turn").await?;
        Ok(())
    }

    async fn build(&self) -> anyhow::Result<u64> {
        self.build_since(self.now - Duration::days(60)).await
    }

    async fn build_since(&self, finish_checks_since: DateTime<Utc>) -> anyhow::Result<u64> {
        let cfg = BuildConfig {
            settle: Duration::minutes(10),
            decisions: None,
            finish_checks_since,
        };
        let report = build_sessions(&self.persist, &[self.session], self.now, &cfg).await?;
        Ok(report.finish_checks)
    }

    async fn recorded(&self) -> anyhow::Result<Vec<(i64, Option<String>)>> {
        Ok(sqlx::query_as(
            "SELECT operator_turn_id, finish_check FROM memory.turn_facts
              WHERE session_id = $1 ORDER BY operator_turn_id",
        )
        .bind(self.session)
        .fetch_all(self.persist.pool())
        .await?)
    }

    async fn report(&self, query: FinishChecksQuery) -> anyhow::Result<FinishChecks> {
        let query = FinishChecksQuery {
            project_id: Some(self.project),
            ..query
        };
        Ok(load(&self.persist, query, self.now).await?)
    }
}

#[tokio::test]
async fn build_sessions_with_checks_among_the_turns_records_what_each_found() -> anyhow::Result<()>
{
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let asked = f
        .turn("Rename the export button", Some("Renamed it."), 1)
        .await?;
    let found = f
        .turn(
            &check("1. Rename the export button"),
            Some("The guide still said Save."),
            1,
        )
        .await?;
    let nothing = f
        .turn(
            &check("1. Rename the export button"),
            Some("Nothing was missing."),
            1,
        )
        .await?;
    let unanswered = f
        .turn(&check("1. Rename the export button"), None, 1)
        .await?;

    assert_eq!(f.build().await?, 2);
    assert_eq!(
        f.recorded().await?,
        vec![
            (asked, None),
            (found, Some("found".to_owned())),
            (nothing, Some("nothing".to_owned())),
            (unanswered, None),
        ]
    );
    assert_eq!(f.build().await?, 0);
    f.db.cleanup().await
}

#[tokio::test]
async fn record_without_execute_counts_the_old_turns_and_writes_none() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let turn = f
        .turn(&check("1. Send it"), Some("It was not sent."), 40)
        .await?;
    f.build().await?;
    sqlx::query("UPDATE memory.turn_facts SET finish_check = NULL WHERE operator_turn_id = $1")
        .bind(turn)
        .execute(f.persist.pool())
        .await?;

    let would_write = async |days| {
        let since = f.now - Duration::days(days);
        record(&f.persist, &[f.session], since, false).await
    };
    assert_eq!(would_write(41).await?, 1);
    assert_eq!(would_write(39).await?, 0);
    assert_eq!(f.recorded().await?, vec![(turn, None)]);
    f.db.cleanup().await
}

#[tokio::test]
async fn build_sessions_with_an_old_and_a_new_check_reads_the_last_two_days() -> anyhow::Result<()>
{
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let old = f.turn(&check("1. Send it"), Some("Not sent."), 3).await?;
    let new = f.turn(&check("1. Send it"), Some("Not sent."), 1).await?;
    assert_eq!(f.build_since(closed_lately(f.now)).await?, 1);
    assert_eq!(
        f.recorded().await?,
        vec![(old, None), (new, Some("found".to_owned()))]
    );
    f.db.cleanup().await
}

#[tokio::test]
async fn load_for_a_project_counts_its_weeks_and_pages_its_finds() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let asks = "1. Send the note\n   to the whole team";
    let older = f.turn(&check(asks), Some("It was not sent."), 9).await?;
    let same_moment = f.turn(&check(asks), Some("No reply was read."), 9).await?;
    let newest = f
        .turn(&check(asks), Some("One name\n\nwas missing."), 1)
        .await?;
    f.turn(&check(asks), Some("Nothing was missing."), 1)
        .await?;
    f.turn(&check(asks), Some("Too old to count."), 200).await?;
    f.build().await?;

    let first = f
        .report(FinishChecksQuery {
            days: Some(14),
            limit: Some(2),
            ..FinishChecksQuery::default()
        })
        .await?;
    let weeks: Vec<(i64, i64)> = first.weeks.iter().map(|w| (w.checks, w.finds)).collect();
    assert_eq!((first.checks, first.finds), (4, 3));
    assert_eq!(weeks, vec![(2, 2), (2, 1)]);
    assert_eq!(first.projects.len(), 1);
    let turns: Vec<i64> = first.found.iter().map(|find| find.turn_id).collect();
    assert_eq!(turns, vec![newest, same_moment]);
    assert_eq!(first.found[0].missing, "One name\n\nwas missing.");
    assert_eq!(first.found[0].asks, asks);
    assert_eq!(
        first.found[0].session_title.as_deref(),
        Some("Rename the export button")
    );

    let rest = f
        .report(FinishChecksQuery {
            days: Some(14),
            limit: Some(2),
            before: first.next_before,
            ..FinishChecksQuery::default()
        })
        .await?;
    let turns: Vec<i64> = rest.found.iter().map(|find| find.turn_id).collect();
    assert_eq!((turns, rest.next_before), (vec![older], None));
    f.db.cleanup().await
}

#[tokio::test]
async fn a_check_is_read_by_its_answer_and_not_by_what_was_said_on_the_way() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let found = f
        .turn(&check("1. Send it"), Some("I look at the mail."), 1)
        .await?;
    f.goes_on(found, "primary", &["It is still a draft."])
        .await?;
    f.goes_on(found, "primary", &["One thing was missing:", "the mail."])
        .await?;
    f.goes_on(found, "monitor_sidecar", &["{\"state\":\"done\"}"])
        .await?;
    let clean = f
        .turn(&check("1. Send it"), Some("I look at the mail."), 1)
        .await?;
    f.goes_on(clean, "primary", &["Nothing was missing."])
        .await?;

    f.build().await?;
    assert_eq!(
        f.recorded().await?,
        vec![
            (found, Some("found".to_owned())),
            (clean, Some("nothing".to_owned()))
        ]
    );
    let report = f.report(FinishChecksQuery::default()).await?;
    assert_eq!((report.checks, report.finds), (2, 1));
    assert_eq!(
        report.found[0].missing,
        "One thing was missing:\n\nthe mail."
    );
    f.db.cleanup().await
}
