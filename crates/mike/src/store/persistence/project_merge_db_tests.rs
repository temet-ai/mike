use crate::analysis::{EmbeddingConfig, EmbeddingService};
use crate::lesson_worker::session_consolidation::{Pass, PassOptions, consolidate_project};
use crate::scoped_work::Executor;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::lessons::NewLessonWrite;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::project_work::{Claim, Progress, Ready};
use crate::store::persistence::web_repo::WebPersist as _;
use crate::store::persistence::work_threads::{
    CheckpointInput, HistoryPage, MetaUpdate, StateFields,
};
use uuid::Uuid;

use super::ProjectMergeError;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{
    TestDbHandle, acquire_ephemeral_db, seed_project, seed_two_sessions,
};

struct Db {
    _db: TestDbHandle,
    handle: PersistHandle,
    machine: Uuid,
}

async fn db() -> anyhow::Result<Db> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = db.persist().await?;
    let machine = Uuid::new_v4();
    crate::store::persistence::test_support::seed_machine(handle.pool(), machine).await?;
    handle.set_host_machine(machine);
    Ok(Db {
        _db: db,
        handle,
        machine,
    })
}

async fn project_of(handle: &PersistHandle, session: Uuid) -> anyhow::Result<(i64, String)> {
    Ok(sqlx::query_as(
        "SELECT project_id, project_resolution FROM sessions.sessions WHERE session_uuid = $1",
    )
    .bind(session)
    .fetch_one(handle.pool())
    .await?)
}

async fn uuid_of(handle: &PersistHandle, project: i64) -> anyhow::Result<Uuid> {
    Ok(
        sqlx::query_scalar("SELECT project_uuid FROM projects.projects WHERE id = $1")
            .bind(project)
            .fetch_one(handle.pool())
            .await?,
    )
}

async fn location(db: &Db, project: i64, root: &str) -> anyhow::Result<Uuid> {
    Ok(sqlx::query_scalar(
        "INSERT INTO projects.locations (project_id, machine_uuid, root_path, replacement_done_at)
         VALUES ($1, $2, $3, now()) RETURNING location_uuid",
    )
    .bind(project)
    .bind(db.machine)
    .bind(root)
    .fetch_one(db.handle.pool())
    .await?)
}

async fn seed_scoped_rows(handle: &PersistHandle, project: i64) -> anyhow::Result<()> {
    sqlx::query(
        "WITH r AS (
           INSERT INTO rules.rules (uuid, kind_id, value, action_id, source_id, project_id)
           SELECT gen_random_uuid(), k.id, 'x', a.id, s.id, $1
             FROM rules.kinds k, rules.actions a, rules.sources s LIMIT 1
         ), run AS (
           INSERT INTO launch.runs (run_id, backend, project_id) VALUES ('merge-run', 'test', $1)
         )
         INSERT INTO launch.fleets (slug, project_id) VALUES ('merge-fleet', $1)",
    )
    .bind(project)
    .execute(handle.pool())
    .await?;
    Ok(())
}

async fn count(handle: &PersistHandle, sql: &'static str, project: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(sql)
        .bind(project)
        .fetch_one(handle.pool())
        .await?)
}

#[tokio::test]
async fn merge_moves_rules_fleets_runs_and_topics() -> anyhow::Result<()> {
    let db = db().await?;
    let handle = &db.handle;
    let main = seed_project(handle.pool(), "/src/app").await?;
    let worktree = seed_project(handle.pool(), "/src/wt").await?;
    seed_scoped_rows(handle, worktree).await?;
    sqlx::query(
        "INSERT INTO memory.recall_topics (project_id, topic, mapped, seen_at) VALUES
           ($1, 'shared', 'from-source', now() - interval '2 hours'),
           ($1, 'only-source', 'kept', now()),
           ($2, 'shared', NULL, now())",
    )
    .bind(worktree)
    .bind(main)
    .execute(handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO memory.topic_merges
                (project_id, from_topic, to_topic, status, found_by, decided_by) VALUES
           ($1, 'deploy steps', 'deploys', 'kept_apart', 'shared_words', 'operator'),
           ($2, 'deploy steps', 'deploys', 'suggested', 'shared_words', 'mike')",
    )
    .bind(worktree)
    .bind(main)
    .execute(handle.pool())
    .await?;

    handle
        .web()
        .merge_project_into(&worktree.to_string(), uuid_of(handle, main).await?)
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;

    for (table, sql) in [
        (
            "rules.rules",
            "SELECT count(*) FROM rules.rules WHERE project_id = $1",
        ),
        (
            "launch.fleets",
            "SELECT count(*) FROM launch.fleets WHERE project_id = $1",
        ),
        (
            "launch.runs",
            "SELECT count(*) FROM launch.runs WHERE project_id = $1",
        ),
    ] {
        assert_eq!(count(handle, sql, main).await?, 1, "{table}");
        assert_eq!(count(handle, sql, worktree).await?, 0, "{table}");
    }
    let topics: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT topic, mapped FROM memory.recall_topics WHERE project_id = $1 ORDER BY topic",
    )
    .bind(main)
    .fetch_all(handle.pool())
    .await?;
    assert_eq!(
        topics,
        vec![
            ("only-source".to_string(), Some("kept".to_string())),
            ("shared".to_string(), Some("from-source".to_string())),
        ]
    );
    let apart: Vec<(i64, String)> =
        sqlx::query_as("SELECT project_id, status FROM memory.topic_merges")
            .fetch_all(handle.pool())
            .await?;
    assert_eq!(apart, [(main, "kept_apart".to_owned())]);
    let left = "SELECT count(*) FROM memory.recall_topics WHERE project_id = $1";
    assert_eq!(count(handle, left, worktree).await?, 0);
    assert!(matches!(
        handle
            .web()
            .merge_project_into(&main.to_string(), uuid_of(handle, main).await?)
            .await,
        Err(ProjectMergeError::SameProject)
    ));
    Ok(())
}

#[tokio::test]
async fn merge_keeps_session_resolution_then_deeper_location_replaces() -> anyhow::Result<()> {
    let db = db().await?;
    let handle = &db.handle;
    let main = seed_project(handle.pool(), "/src/app").await?;
    let source = seed_project(handle.pool(), "/src/side").await?;
    let outer = location(&db, source, "/src/side").await?;
    let sessions = [Uuid::new_v4(), Uuid::new_v4()];
    seed_two_sessions(
        handle.pool(),
        &sessions[0].to_string(),
        &sessions[1].to_string(),
        source,
    )
    .await?;
    sqlx::query(
        "UPDATE sessions.sessions
            SET project_resolution = 'location', location_uuid = $2, machine_uuid = $3,
                cwd = '/src/side/deep/x'
          WHERE session_uuid = ANY($1)",
    )
    .bind(sessions.to_vec())
    .bind(outer)
    .bind(db.machine)
    .execute(handle.pool())
    .await?;

    let merged = handle
        .web()
        .merge_project_into("/src/side", uuid_of(handle, main).await?)
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    assert_eq!(merged.sessions_moved, 2);
    assert_eq!(
        project_of(handle, sessions[0]).await?,
        (main, "location".into())
    );

    let deeper = handle
        .add_location(main, db.machine, "/src/side/deep")
        .await?
        .location()
        .ok_or_else(|| anyhow::anyhow!("the deeper location was refused"))?;
    let placed: (Option<Uuid>, i64) = sqlx::query_as(
        "SELECT location_uuid, project_id FROM sessions.sessions WHERE session_uuid = $1",
    )
    .bind(sessions[1])
    .fetch_one(handle.pool())
    .await?;
    assert_eq!(placed, (Some(deeper), main));
    let listed: Vec<String> = handle
        .launch()
        .list_projects()
        .await?
        .into_iter()
        .map(|row| row.project_path)
        .collect();
    assert!(!listed.contains(&"/src/side".to_string()));
    Ok(())
}

#[tokio::test]
async fn merge_carries_check_commands_and_keeps_the_survivors() -> anyhow::Result<()> {
    use crate::store::persistence::project_state::{CheckKind, CheckSetter};
    let db = db().await?;
    let handle = &db.handle;
    let survivor = seed_project(handle.pool(), "/src/checks-main").await?;
    let merged = seed_project(handle.pool(), "/src/checks-wt").await?;
    handle
        .set_project_check(
            survivor,
            CheckKind::Test,
            "make test",
            CheckSetter::Operator,
        )
        .await?;
    handle
        .set_project_check(merged, CheckKind::Test, "cargo test", CheckSetter::Operator)
        .await?;
    handle
        .set_project_check(merged, CheckKind::Lint, "make lint", CheckSetter::Fleet)
        .await?;

    handle
        .web()
        .merge_project_into(&merged.to_string(), uuid_of(handle, survivor).await?)
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;

    let checks = handle.project_checks(survivor).await?;
    assert_eq!(
        checks.test.map(|check| check.command).as_deref(),
        Some("make test")
    );
    assert_eq!(
        checks.lint.map(|check| (check.command, check.set_by)),
        Some(("make lint".to_owned(), CheckSetter::Fleet))
    );
    Ok(())
}

async fn waiting_lesson(handle: &PersistHandle, project: i64) -> anyhow::Result<i64> {
    let lesson = handle
        .lessons()
        .create_lesson_with_topic(NewLessonWrite {
            project_id: project,
            kind: "convention",
            text: "Moves with its project",
            topic: None,
            source_turn_id: None,
            agent_id: None,
            session_db_id: None,
            request_id: None,
        })
        .await?;
    Ok(lesson.id)
}

async fn executor(db: &Db) -> anyhow::Result<Executor> {
    let boot_id = sqlx::query_scalar(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, heartbeat_at)
         VALUES ($1, gen_random_uuid(), 'shared', now()) RETURNING id",
    )
    .bind(db.machine)
    .fetch_one(db.handle.pool())
    .await?;
    Ok(Executor {
        machine: db.machine,
        boot_id,
    })
}

async fn claims(handle: &PersistHandle, executor: Executor) -> anyhow::Result<Vec<Claim>> {
    let at_once = Ready::AfterIdle(chrono::Duration::seconds(-5));
    Ok(handle
        .lessons()
        .claim_projects(executor, at_once, 2)
        .await?)
}

async fn wait_until_the_merge_waits(handle: &PersistHandle) -> anyhow::Result<()> {
    let waiting = async {
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                  WHERE datname = current_database() AND wait_event_type = 'Lock'
                    AND query LIKE '%projects.projects%')",
            )
            .fetch_one(handle.pool())
            .await?;
            if blocked {
                return anyhow::Ok(());
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(4), waiting).await?
}

async fn embedder() -> (wiremock::MockServer, EmbeddingService) {
    let server = wiremock::MockServer::start().await;
    let answer = serde_json::json!({"data": [{"embedding": vec![0.25_f32; 768]}]});
    wiremock::Mock::given(wiremock::matchers::path("/embeddings"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(answer))
        .mount(&server)
        .await;
    let service = EmbeddingService::new(&EmbeddingConfig {
        enabled: true,
        url: server.uri(),
        ..Default::default()
    });
    (server, service)
}

#[tokio::test]
async fn merging_a_project_closes_its_work_and_moves_its_lessons() -> anyhow::Result<()> {
    let db = db().await?;
    let handle = &db.handle;
    let survivor = seed_project(handle.pool(), "/src/work-main").await?;
    let source = seed_project(handle.pool(), "/src/work-wt").await?;
    let lesson = waiting_lesson(handle, source).await?;
    let executor = executor(&db).await?;
    let claim = claims(handle, executor)
        .await?
        .pop()
        .ok_or_else(|| anyhow::anyhow!("the project was not claimed"))?;
    assert_eq!(claim.project_id, source);

    let mut consolidation = handle.pool().begin().await?;
    assert!(claim.lock(&mut consolidation).await?);
    let merging = tokio::spawn({
        let handle = handle.clone();
        let target = uuid_of(&handle, survivor).await?;
        async move {
            handle
                .web()
                .merge_project_into(&source.to_string(), target)
                .await
                .map_err(|e| anyhow::anyhow!("{e:?}"))
        }
    });
    wait_until_the_merge_waits(handle).await?;
    claim
        .wait(&mut consolidation, Progress::of(&claim), "HTTP 503")
        .await?;
    consolidation.commit().await?;
    merging.await??;

    let closed: (Option<String>, Option<Uuid>) = sqlx::query_as(
        "SELECT closed_reason, machine_uuid FROM state.project_work WHERE project_id = $1",
    )
    .bind(source)
    .fetch_one(handle.pool())
    .await?;
    assert_eq!(closed, (Some("merged".to_owned()), None));
    let (_server, embedding) = embedder().await;
    let options = PassOptions {
        dedup_threshold: 0.85,
        batch: 50,
    };
    assert_eq!(
        consolidate_project(handle, &embedding, &claim, options).await?,
        Pass::Dropped,
        "a run still in flight must not save into a merged project"
    );

    let claimed = claims(handle, executor).await?;
    assert_eq!(
        claimed.iter().map(|c| c.project_id).collect::<Vec<_>>(),
        [survivor]
    );
    assert_eq!(
        consolidate_project(handle, &embedding, &claimed[0], options).await?,
        Pass::Settled { promoted: 1 }
    );
    assert!(claims(handle, executor).await?.is_empty());
    let promoted: Vec<i64> = sqlx::query_scalar(
        "SELECT project_id FROM memory.consolidation_actions WHERE lesson_id = $1",
    )
    .bind(lesson)
    .fetch_all(handle.pool())
    .await?;
    assert_eq!(promoted, [survivor]);
    Ok(())
}

const TLDRS: [&str; 2] = ["written in the main checkout", "written in the worktree"];

#[tokio::test]
async fn merge_of_two_projects_with_the_same_thread_slug_keeps_both_threads_in_reach()
-> anyhow::Result<()> {
    let db = db().await?;
    let handle = &db.handle;
    let main = seed_project(handle.pool(), "/src/threads-main").await?;
    let worktree = seed_project(handle.pool(), "/src/threads-wt").await?;
    for (project, tldr) in [(main, TLDRS[0]), (worktree, TLDRS[1])] {
        handle
            .launch()
            .checkpoint_work_thread(
                project,
                &CheckpointInput {
                    slug: "importer",
                    tldr,
                    state: StateFields::default(),
                    session_uuid: None,
                    commit_sha: None,
                    contribution: None,
                    meta: MetaUpdate {
                        title: Some("Importer"),
                        ..MetaUpdate::default()
                    },
                },
            )
            .await?;
    }

    sqlx::query(
        "INSERT INTO launch.conditions (machine_uuid, project_id, thread_slug, kind, action, brief)
         VALUES ($1, $2, 'importer', 'time', 'message', 'go on with the importer')",
    )
    .bind(Uuid::new_v4())
    .bind(worktree)
    .execute(handle.pool())
    .await?;

    handle
        .web()
        .merge_project_into(&worktree.to_string(), uuid_of(handle, main).await?)
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;

    let threads: Vec<(String, String)> = sqlx::query_as(
        "SELECT t.slug, s.tldr FROM work.threads t JOIN work.thread_state s ON s.thread_id = t.id
          WHERE t.project_id = $1 ORDER BY s.tldr",
    )
    .bind(main)
    .fetch_all(handle.pool())
    .await?;
    let [(kept, in_main), (renamed, in_worktree)] = threads.as_slice() else {
        anyhow::bail!("every read goes through the surviving project, which has {threads:?}");
    };
    assert_eq!((kept.as_str(), in_main.as_str()), ("importer", TLDRS[0]));
    assert_eq!(in_worktree, TLDRS[1]);
    let detail = handle
        .launch()
        .get_work_thread(main, renamed, HistoryPage::default())
        .await?;
    assert_eq!(detail.thread.title.as_deref(), Some("Importer"));
    let awaited: (i64, String) =
        sqlx::query_as("SELECT project_id, thread_slug FROM launch.conditions")
            .fetch_one(handle.pool())
            .await?;
    assert_eq!(
        awaited,
        (main, renamed.clone()),
        "an armed condition keeps pointing at the thread it was registered for"
    );
    Ok(())
}
