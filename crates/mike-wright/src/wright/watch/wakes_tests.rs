use std::sync::Arc;
use std::time::Duration;

use chrono::DateTime;
use serde_json::{Value, json};
use sqlx::postgres::PgListener;
use tokio::time::Instant;
use uuid::Uuid;

use super::fixtures_tests::Db;
use super::notices::{Noticed, Notices};
use super::wakes::{CHANGE_DELAY, ERROR_DELAY, Wakes, Woken};
use super::{run_scope, run_woken};
use crate::change_feed::ChangeFeed;
use crate::mike_state::MikeState;
use crate::store::models::{ProxyEvent, RowChangedTable};
use crate::store::persistence::state::mike_now::MikeNowRow;
use crate::store::persistence::wright_repo::WrightPersist as _;
use crate::wright::RunScope;

const PER_MACHINE: &str = "per_machine_fixture";
const PER_MACHINE_QUERY: &str = "WITH asked AS MATERIALIZED (
    SELECT k.machine_uuid, k.detail
      FROM projects.machine_capabilities k
     WHERE k.capability = 'setting:fixture'
       AND ($1->'subjects' IS NULL OR $1->'subjects' ? k.machine_uuid::text)
)
SELECT 'fixture'::text, machine_uuid::text,
       jsonb_build_object('subject', machine_uuid, 'failures', detail::int)
  FROM asked
 WHERE detail::int > 0";

type RunRow = (String, Option<String>, String);

async fn runs(db: &Db) -> anyhow::Result<Vec<RunRow>> {
    Ok(sqlx::query_as(
        "SELECT check_name, subject, outcome FROM wright.check_runs ORDER BY check_name, id",
    )
    .fetch_all(db.handle.pool())
    .await?)
}

fn state(machines: &[Uuid]) -> MikeState {
    MikeState {
        read_at: Some(DateTime::UNIX_EPOCH),
        machines: machines
            .iter()
            .map(|uuid| MikeNowRow::for_tests(*uuid))
            .collect(),
        ..MikeState::default()
    }
}

fn after(before: &MikeState, now: &MikeState) -> anyhow::Result<Woken> {
    let start = Instant::now();
    let mut wakes = Wakes::default();
    wakes.pass_over(before);
    wakes.note_state(now, start);
    wakes
        .take_due(start + CHANGE_DELAY)
        .ok_or_else(|| anyhow::anyhow!("no change was due"))
}

fn link_failed(before: &MikeState, machine: Uuid) -> MikeState {
    let mut now = before.clone();
    for row in &mut now.machines {
        if row.machine_uuid == machine {
            row.links = json!([{"link": "provider:codex", "condition": "logged_out"}]);
        }
    }
    now
}

async fn machine(db: &Db, capability: &str, detail: &str) -> anyhow::Result<Uuid> {
    let uuid = Uuid::new_v4();
    sqlx::query(
        "WITH m AS (INSERT INTO projects.machines (machine_uuid, name)
                    VALUES ($1, $1::text) RETURNING machine_uuid)
         INSERT INTO projects.machine_capabilities (machine_uuid, capability, ok, detail)
         SELECT machine_uuid, $2, false, $3 FROM m",
    )
    .bind(uuid)
    .bind(capability)
    .bind(detail)
    .execute(db.handle.pool())
    .await?;
    Ok(uuid)
}

async fn heard(listener: &mut PgListener, feed: &ChangeFeed) -> anyhow::Result<String> {
    let notice = tokio::time::timeout(Duration::from_secs(10), listener.recv()).await??;
    let payload: Value = serde_json::from_str(notice.payload())?;
    let table = serde_json::from_value(payload["table"].clone())?;
    let id: String = serde_json::from_value(payload["id"].clone())?;
    feed.observe(&ProxyEvent::RowChanged {
        table,
        id: id.clone(),
        session_id: serde_json::from_value(payload["session_id"].clone())?,
        op: serde_json::from_value(payload["op"].clone())?,
    });
    assert_eq!(table, RowChangedTable::RequestErrors);
    Ok(id)
}

#[tokio::test]
async fn a_request_error_written_by_another_machine_wakes_its_check() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let feed = ChangeFeed::new();
    let (_states, states) = tokio::sync::watch::channel(Arc::new(MikeState::default()));
    let mut notices = Notices::new(states, feed.clone());
    let session = db.session(Uuid::new_v4(), "1 minute").await?;
    let request = db.request(session, "1 minute", "primary").await?;
    let mut listener = PgListener::connect(&db.db.database_url).await?;
    listener.listen("proxy.row_changed").await?;

    db.request_error(request, "client cancelled").await?;
    db.request_error(request, "stream aborted").await?;
    let aborted: i64 =
        sqlx::query_scalar("SELECT id FROM requests.errors WHERE message = 'stream aborted'")
            .fetch_one(db.handle.pool())
            .await?;
    assert_eq!(heard(&mut listener, &feed).await?, aborted.to_string());
    assert_eq!(notices.next().await, Noticed::RequestError);

    let start = Instant::now();
    let mut wakes = Wakes::default();
    wakes.note_error(start);
    let woken = wakes
        .take_due(start + ERROR_DELAY)
        .ok_or_else(|| anyhow::anyhow!("the error was not due"))?;
    run_woken(&db.ctx(), &woken).await?;
    assert_eq!(
        runs(&db).await?,
        [("request_failures".to_owned(), None, "pass".to_owned())]
    );
    let (by, waited): (Vec<String>, bool) =
        sqlx::query_as("SELECT woken_by, woken_at <= started_at FROM wright.check_runs")
            .fetch_one(db.handle.pool())
            .await?;
    assert_eq!(by, ["request_error"]);
    assert!(waited);
    db.cleanup().await
}

#[tokio::test]
async fn a_link_failure_runs_only_the_checks_that_depend_on_it() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let before = state(&[a, b]);
    let woken = after(&before, &link_failed(&before, a))?;
    run_woken(&db.ctx(), &woken).await?;
    let pass = || "pass".to_owned();
    assert_eq!(
        runs(&db).await?,
        [
            ("llm_role_errors".to_owned(), None, pass()),
            (
                "setting_machine_cannot_run".to_owned(),
                Some(a.to_string()),
                pass()
            ),
            ("setting_no_machine_can_run".to_owned(), None, pass()),
        ]
    );
    db.cleanup().await
}

struct Two {
    db: Db,
    a: Uuid,
    b: Uuid,
}

impl Two {
    async fn boot() -> anyhow::Result<Self> {
        let db = Db::boot().await?;
        sqlx::query(
            "INSERT INTO wright.checks (name, source, cadence, expects, probe, query, params)
             VALUES ($1, 'workers', 'regular', 'no failures', 'sql', $2, $3)",
        )
        .bind(PER_MACHINE)
        .bind(PER_MACHINE_QUERY)
        .bind(json!({"wakes": ["link"], "subject": "machine"}))
        .execute(db.handle.pool())
        .await?;
        let a = machine(&db, "setting:fixture", "1").await?;
        let b = machine(&db, "setting:fixture", "1").await?;
        Ok(Self { db, a, b })
    }

    async fn detail(&self, machine: Uuid, detail: &str) -> anyhow::Result<()> {
        sqlx::query("UPDATE projects.machine_capabilities SET detail = $2 WHERE machine_uuid = $1")
            .bind(machine)
            .bind(detail)
            .execute(self.db.handle.pool())
            .await?;
        Ok(())
    }

    async fn changed(&self, machine: Uuid) -> anyhow::Result<()> {
        let before = state(&[self.a, self.b]);
        let woken = after(&before, &link_failed(&before, machine))?;
        let check = self.check().await?;
        for scope in super::wakes::scopes(&check, &woken).map_err(anyhow::Error::msg)? {
            run_scope(&self.db.ctx(), &check, scope).await;
        }
        Ok(())
    }

    async fn check(&self) -> anyhow::Result<crate::store::persistence::wright::CheckRow> {
        self.db
            .handle
            .wright()
            .wright_check(PER_MACHINE)
            .await?
            .ok_or_else(|| anyhow::anyhow!("the fixture check is gone"))
    }

    async fn whole(&self) -> anyhow::Result<()> {
        run_scope(&self.db.ctx(), &self.check().await?, RunScope::default()).await;
        Ok(())
    }

    async fn outcomes(&self, subject: Option<Uuid>) -> anyhow::Result<Vec<String>> {
        Ok(runs(&self.db)
            .await?
            .into_iter()
            .filter(|(_, of, _)| *of == subject.map(|uuid| uuid.to_string()))
            .map(|(_, _, outcome)| outcome)
            .collect())
    }

    async fn problem(&self, machine: Uuid) -> anyhow::Result<(i64, String, Value)> {
        Ok(sqlx::query_as(
            "SELECT p.id, p.state, jsonb_build_object('problem', p, 'episode', e)
               FROM wright.problems p
               JOIN wright.episodes e ON e.problem_id = p.id
              WHERE p.resource = $1::text",
        )
        .bind(machine)
        .fetch_one(self.db.handle.pool())
        .await?)
    }
}

#[tokio::test]
async fn b_records_its_own_result_while_a_fails_on_the_same_check() -> anyhow::Result<()> {
    let two = Two::boot().await?;
    two.whole().await?;
    assert_eq!(two.problem(two.a).await?.1, "open");
    let b_before = two.problem(two.b).await?;
    assert_eq!(b_before.1, "open");

    two.detail(two.a, "not a number").await?;
    two.changed(two.a).await?;
    assert_eq!(two.outcomes(Some(two.a)).await?, ["unknown"]);
    assert_eq!(two.outcomes(Some(two.b)).await?, Vec::<String>::new());
    assert_eq!(two.problem(two.b).await?, b_before);

    two.detail(two.b, "0").await?;
    two.changed(two.b).await?;
    assert_eq!(two.outcomes(Some(two.b)).await?, ["pass"]);
    assert_eq!(two.problem(two.b).await?.1, "healthy");
    assert_eq!(two.problem(two.a).await?.1, "open");

    two.whole().await?;
    assert_eq!(two.outcomes(None).await?, ["fail", "unknown"]);
    assert_eq!(two.outcomes(Some(two.a)).await?, ["unknown", "unknown"]);
    assert_eq!(two.outcomes(Some(two.b)).await?, ["pass"]);

    crate::mike_state::cache().offer(state(&[two.a, two.b]));
    two.whole().await?;
    assert_eq!(two.outcomes(Some(two.b)).await?, ["pass", "pass"]);
    assert_eq!(two.problem(two.a).await?.1, "open");
    two.db.cleanup().await
}

#[tokio::test]
async fn a_narrowed_run_of_b_does_not_settle_a_repair_or_a_known_fix_of_a() -> anyhow::Result<()> {
    let two = Two::boot().await?;
    two.whole().await?;
    let pool = two.db.handle.pool();
    let (a, _, _) = two.problem(two.a).await?;
    sqlx::query("UPDATE wright.check_runs SET finished_at = now() - interval '9 days'")
        .execute(pool)
        .await?;
    sqlx::query(
        "WITH fix AS (
             INSERT INTO wright.remedies (name, kind, action, check_name, daily_limit, max_resources,
                                          measure_after_passes)
             VALUES ('fixture_fix', 'setting', 'set_setting', $2, 5, 5, 1) RETURNING name)
         INSERT INTO wright.actions (remedy, problem_id, episode_id, state, verified_at)
         SELECT fix.name, $1, e.id, 'verified', now() - interval '3 days'
           FROM fix JOIN wright.episodes e ON e.problem_id = $1",
    )
    .bind(a)
    .bind(PER_MACHINE)
    .execute(pool)
    .await?;
    two.changed(two.b).await?;
    let web = two.db.handle.wright();
    assert_eq!(web.measure_wright_actions(3).await?, []);

    sqlx::query(
        "WITH run AS (
             INSERT INTO wright.investigations (mode, problem_id, session_uuid, state, host,
                                                deadline_at, ended_at)
             VALUES ('investigate', $1, gen_random_uuid(), 'finished', 'test', now(), now())
             RETURNING id),
         found AS (
             INSERT INTO wright.findings (investigation_id, problem_id, symptom, suspected_cause,
                                          cause_established, kind, remedy, evidence)
             SELECT id, $1, 's', 'c', false, 'unknown', 'r', '[1]' FROM run RETURNING id),
         well AS (
             UPDATE wright.problems SET state = 'healthy', healthy_at = now() - interval '2 days'
              WHERE id = $1)
         INSERT INTO wright.repairs (finding_id, problem_id, owning_part, state, worktree, branch,
                                     merge_sha, landed_at, deployed_at)
         SELECT id, $1, 'x', 'deployed', 'w', 'b', 'sha', now() - interval '3 days',
                now() - interval '3 days' FROM found",
    )
    .bind(a)
    .execute(pool)
    .await?;
    assert_eq!(web.mark_wright_repairs_healthy().await?, Vec::<i64>::new());

    two.detail(two.a, "0").await?;
    two.changed(two.a).await?;
    assert_eq!(web.mark_wright_repairs_healthy().await?.len(), 1);
    assert_eq!(web.measure_wright_actions(3).await?.len(), 1);
    two.db.cleanup().await
}
