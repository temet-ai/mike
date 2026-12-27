use super::left_out::LEFT_OUT;
use super::*;
use crate::lesson_proposer::techniques::older::{learn, slice};

const CHECK: &str = "cargo nextest run -p app | tail -1";
const FAILED: &str = "Summary [ 1.0s] 9 tests run: 7 passed, 2 failed, 0 skipped";
const PASSED: &str = "Summary [ 1.0s] 9 tests run: 9 passed, 0 skipped";

fn recovery() -> Value {
    json!([
        {"tool": "Bash", "input": {"command": CHECK}, "output": FAILED},
        {"tool": "Edit", "input": {"file_path": "/work/app/src/lib.rs"}, "output": "done"},
        {"tool": "Bash", "input": {"command": CHECK}, "output": PASSED},
    ])
}

impl World {
    async fn recovered(&self, at: DateTime<Utc>) -> anyhow::Result<i64> {
        let pool = self.handle.pool();
        let session = uuid::Uuid::new_v4();
        let session_id: i64 = sqlx::query_scalar(
            "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
             VALUES ($1, $2, $3, $3) RETURNING id",
        )
        .bind(session)
        .bind(self.project_id)
        .bind(at)
        .fetch_one(pool)
        .await?;
        test_support::seed_session_turns(pool, &session.to_string(), self.project_id, 3).await?;
        sqlx::query(
            "WITH dated AS (
                 UPDATE memory.operator_turns SET created_at = $2::timestamptz, closed_at = $2 + interval '1 hour'
                  WHERE session_id = $1)
             UPDATE requests.requests r SET operator_turn_id = t.id, created_at = $2
               FROM memory.operator_turns t
              WHERE t.session_id = $1 AND t.start_request_id = r.id",
        )
        .bind(session_id)
        .bind(at)
        .execute(pool)
        .await?;
        sqlx::query(
            "WITH step AS (
                 SELECT r.id AS request_id, s.value, $3::timestamptz + s.place * interval '10 minutes' AS called_at
                   FROM jsonb_array_elements($2::jsonb) WITH ORDINALITY AS s(value, place)
                   JOIN (SELECT id, row_number() OVER (ORDER BY id) AS place
                           FROM requests.requests WHERE session_id = $1) r USING (place)
             ), used AS (
                 INSERT INTO tools.uses (wire_tool_use_id, request_id, ord, tool_name, input, file_path,
                                         session_id, created_at)
                 SELECT 'toolu_older_' || request_id, request_id, 0, value ->> 'tool', value -> 'input',
                        value #>> '{input,file_path}', $1::bigint, called_at
                   FROM step
                 RETURNING id, request_id)
             INSERT INTO tools.results (request_id, ord, tool_use_id, session_id, is_error, content,
                                        content_sha256, content_bytes, created_at)
             SELECT request_id, 0, used.id, $1::bigint, false, step.value -> 'output', 'sha', 1,
                    step.called_at + interval '1 minute'
               FROM used JOIN step USING (request_id)",
        )
        .bind(session_id)
        .bind(recovery())
        .bind(at)
        .execute(pool)
        .await?;
        Ok(session_id)
    }

    pub(super) async fn recovered_find(&self) -> anyhow::Result<WorkedFind> {
        let (since, until) = slice(Utc::now());
        let session = self.recovered(since + TimeDelta::days(1)).await?;
        let found = discovery::discover(&self.handle, since, until)
            .await?
            .into_iter()
            .find(|found| found.session_id == session)
            .ok_or_else(|| anyhow::anyhow!("missing the recovered check"))?;
        assert_eq!(found.request_ids.len(), 3);
        Ok(worked_find(found))
    }

    async fn learn_older(&self, room: Option<Room>, now: DateTime<Utc>) -> TechniqueReport {
        let mut report = TechniqueReport::default();
        if let Some(room) = room {
            learn(&self.bench.deps(), &mut report, room, now).await;
        }
        report
    }
}

fn all_spare() -> Option<Room> {
    Room::for_recent().left_for_older()
}

fn older_counts(report: &TechniqueReport) -> (usize, u64, u64) {
    (report.older_found, report.older_drafted, report.errors)
}

#[tokio::test]
async fn older_work_is_drafted_once_and_never_from_what_is_taken_or_left_out() -> anyhow::Result<()>
{
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let mut draft = drafted("9 passed, 0 skipped");
    draft["method_quote"] = json!("cargo nextest run -p app");
    world.answers(draft, json!({})).await;
    let now = Utc::now();
    let session = world.recovered(slice(now).0 + TimeDelta::days(1)).await?;

    let mut room = Room::for_recent();
    let mut recent = world.worked(None).await?;
    recent.session_id = session;
    assert_eq!(room.pick(vec![recent]).len(), 1);
    let taken = world.learn_older(room.left_for_older(), now).await;
    assert_eq!(
        older_counts(&taken),
        (1, 0, 0),
        "recent work took the session"
    );
    for mark in &LEFT_OUT {
        world.leave_out(mark, session).await?;
        let report = world.learn_older(all_spare(), now).await;
        assert_eq!(older_counts(&report), (1, 0, 0), "{}", mark.name);
        world.take_back(mark, session).await?;
    }
    assert_eq!(world.model_calls().await, 0);

    let report = world.learn_older(all_spare(), now).await;
    assert_eq!(older_counts(&report), (1, 1, 0), "{report:?}");
    assert_eq!(report.created, 1, "{report:?}");
    assert_eq!(
        world.example().await?.1,
        "raw",
        "one session is not enough to offer it"
    );
    let again = world.learn_older(all_spare(), now).await;
    assert_eq!(older_counts(&again), (1, 0, 0));
    world.db.cleanup().await
}

#[tokio::test]
async fn older_work_waits_when_the_recent_search_fails_but_not_when_it_finds_nothing()
-> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let deps = world.bench.deps();
    let now = Utc::now();
    let mut report = TechniqueReport::default();
    let room = learn_from_recent(&deps, &mut report, now).await;
    assert_eq!((room, report.errors), (all_spare(), 0));

    sqlx::query("ALTER TABLE tools.uses RENAME TO uses_away")
        .execute(world.handle.pool())
        .await?;
    let room = learn_from_recent(&deps, &mut report, now).await;
    assert_eq!((room, report.errors), (None, 1));
    let report = world.learn_older(all_spare(), now).await;
    assert_eq!(older_counts(&report), (0, 0, 1));
    world.db.cleanup().await
}
