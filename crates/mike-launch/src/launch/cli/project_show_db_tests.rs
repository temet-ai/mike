use chrono::{Duration, Utc};
use uuid::Uuid;

use super::{render_breakdown, render_project};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::location_instructions::LocationInstructions;
use crate::store::persistence::project_state::{
    CheckKind, CheckSetter, InstructionFile, InstructionKind,
};
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};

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
    crate::store::persistence::test_support::seed_named_machine(handle.pool(), machine, "showhost")
        .await?;
    handle.set_host_machine(machine);
    Ok(Db {
        _db: db,
        handle,
        machine,
    })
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

async fn session(
    db: &Db,
    cwd: Option<&str>,
    project: i64,
    location: Option<Uuid>,
    resolution: &str,
) -> anyhow::Result<Uuid> {
    Ok(sqlx::query_scalar(
        "INSERT INTO sessions.sessions
             (session_uuid, project_id, cwd, machine_uuid, location_uuid, project_resolution,
              first_seen, last_seen)
         VALUES (gen_random_uuid(), $1, $2, $3, $4, $5, now(), now())
         RETURNING session_uuid",
    )
    .bind(project)
    .bind(cwd)
    .bind(db.machine)
    .bind(location)
    .bind(resolution)
    .fetch_one(db.handle.pool())
    .await?)
}

#[tokio::test]
async fn project_show_lists_sessions_by_location() -> anyhow::Result<()> {
    let db = db().await?;
    let root = format!("/srv/show-{}", db.machine.simple());
    let project = seed_project(db.handle.pool(), &format!("{root}/app")).await?;
    let main = location(&db, project, &format!("{root}/app")).await?;
    let worktree = location(&db, project, &format!("{root}/app-wt")).await?;
    session(
        &db,
        Some(&format!("{root}/app")),
        project,
        Some(main),
        "location",
    )
    .await?;
    session(
        &db,
        Some(&format!("{root}/app/src")),
        project,
        Some(main),
        "location",
    )
    .await?;
    session(
        &db,
        Some(&format!("{root}/app-wt")),
        project,
        Some(worktree),
        "location",
    )
    .await?;
    session(&db, None, project, None, "operator").await?;

    let state = db
        .handle
        .select_project(&format!("{root}/app"), Some(db.machine))
        .await
        .map_err(|selection| anyhow::anyhow!("{selection}"))?;
    let groups = db.handle.sessions_by_location(state.id, 10).await?;
    let text = render_project(&state, &groups);

    assert!(
        text.contains(&format!("showhost:{root}/app  (2 sessions)")),
        "the main checkout's group lists its two sessions"
    );
    assert!(
        text.contains(&format!("showhost:{root}/app-wt  (1 sessions)")),
        "the worktree's group lists its one session"
    );
    assert!(
        text.contains("no location  (1 sessions)"),
        "the unlocated session has its own group"
    );
    Ok(())
}

#[tokio::test]
async fn project_show_prints_branch_instruction_files_and_checks() -> anyhow::Result<()> {
    let db = db().await?;
    let root = format!("/srv/show-facts-{}", db.machine.simple());
    let project = seed_project(db.handle.pool(), &root).await?;
    let main = location(&db, project, &root).await?;
    let bare = location(&db, project, &format!("{root}-bare")).await?;
    db.handle
        .record_location_instructions(
            db.machine,
            &[
                LocationInstructions {
                    location_uuid: main,
                    default_branch: Some("main".to_owned()),
                    files: vec![InstructionFile {
                        rel_path: "AGENTS.md".to_owned(),
                        kind: InstructionKind::AgentsMd,
                        sha256: "0123456789abcdef".repeat(4),
                        bytes: 10,
                    }],
                },
                LocationInstructions {
                    location_uuid: bare,
                    default_branch: None,
                    files: vec![],
                },
            ],
        )
        .await?;
    db.handle
        .set_project_check(project, CheckKind::Test, "make test", CheckSetter::Operator)
        .await?;

    let state = db
        .handle
        .select_project(&root, Some(db.machine))
        .await
        .map_err(|selection| anyhow::anyhow!("{selection}"))?;
    let text = render_project(&state, &[]);

    assert!(text.contains("    default branch: main\n    instruction files: 1\n"));
    assert!(text.contains("      agents_md  AGENTS.md  0123456789ab\n"));
    assert!(text.contains("    default branch: none\n    instruction files: 0\n"));
    assert!(text.contains("checks:\n  test   make test  (set by operator)\n"));
    assert!(text.contains("  build  none\n"));
    Ok(())
}

#[tokio::test]
async fn unresolved_breakdown_counts_each_reason() -> anyhow::Result<()> {
    let db = db().await?;
    let sentinel = db.handle.sentinel_project_id().await?;
    let root = format!("/srv/breakdown-{}", db.machine.simple());
    let project = seed_project(db.handle.pool(), &format!("{root}/app")).await?;
    let container = seed_project(db.handle.pool(), &root).await?;
    let app = location(&db, project, &format!("{root}/app")).await?;
    let outer = location(&db, container, &root).await?;
    session(
        &db,
        Some(&format!("{root}/app/src")),
        sentinel,
        None,
        "unresolved",
    )
    .await?;
    session(
        &db,
        Some("/tmp/claude-1000/x/scratchpad"),
        sentinel,
        None,
        "unresolved",
    )
    .await?;
    session(&db, None, sentinel, None, "unresolved").await?;
    session(&db, Some("/opt/elsewhere"), sentinel, None, "unresolved").await?;
    session(
        &db,
        Some(&format!("{root}/app")),
        project,
        Some(app),
        "location",
    )
    .await?;
    session(
        &db,
        Some(&format!("{root}/app/x")),
        container,
        Some(outer),
        "location",
    )
    .await?;
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, cwd, project_resolution, first_seen, last_seen)
         VALUES (gen_random_uuid(), $1, '/x', 'unresolved', now(), now())",
    )
    .bind(sentinel)
    .execute(db.handle.pool())
    .await?;

    let until = Utc::now() + Duration::minutes(1);
    let since = until - Duration::hours(1);
    let mine = db.handle.breakdown(Some(db.machine), since, until).await?;
    assert_eq!(mine.count("unresolved", "under_known_location"), 1);
    assert_eq!(mine.count("unresolved", "transient_folder"), 1);
    assert_eq!(mine.count("unresolved", "no_cwd"), 1);
    assert_eq!(mine.count("unresolved", "other"), 1);
    assert_eq!(mine.count("located", "placed"), 1);
    assert_eq!(mine.count("located", "misplaced"), 1);
    let all = db.handle.breakdown(None, since, until).await?;
    assert_eq!(all.count("unresolved", "no_machine"), 1);
    let text = render_breakdown(&mine, since, until);
    assert!(
        text.contains("misplaced: 1"),
        "the breakdown prints the misplaced count"
    );
    Ok(())
}
