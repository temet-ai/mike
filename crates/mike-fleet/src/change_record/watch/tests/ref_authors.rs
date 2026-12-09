use std::time::Duration as StdDuration;

use chrono::{Duration, Utc};
use serde_json::json;
use sqlx::PgPool;

use super::{Db, db, quick, repo, stop, wait_for, watching, watching_root, with_remote};
use crate::change_record::watch::Git;
use crate::change_record::{ChangeEvent, ChangeKind};
use crate::store::persistence::change_record::test_seed::{
    ToolUse, request, response, session, tool_use_with_input,
};

async fn running_command(
    pool: &PgPool,
    db: &Db,
    session_id: i64,
    command: &str,
    started_secs_ago: i64,
) -> anyhow::Result<i64> {
    let at = Utc::now() - Duration::seconds(started_secs_ago);
    let request_id = request(pool, session_id, db.project_id, at).await?;
    response(pool, request_id, at).await?;
    tool_use_with_input(
        pool,
        &ToolUse {
            session_id,
            request_id,
            name: "Bash",
            file_path: None,
            at,
        },
        &json!({"command": command, "timeout": 600_000}),
    )
    .await
}

fn deploy_command(root: &str) -> String {
    format!(
        "cd {root} && timeout 5400 scripts/deploy-infra > /tmp/deploy-infra.log 2>&1; echo \"exit $?\"; tail -12 /tmp/deploy-infra.log"
    )
}

fn named(events: &[ChangeEvent], kind: ChangeKind) -> Vec<&ChangeEvent> {
    events
        .iter()
        .filter(|e| e.kind == kind && e.detail["author"] != "pending")
        .collect()
}

fn assert_ran_by(events: &[ChangeEvent], root: &str, session: i64, tool_use_id: i64) {
    for kind in [ChangeKind::Commit, ChangeKind::Push] {
        let rows = named(events, kind);
        assert_eq!(rows.len(), 1, "{root} {kind:?}: {events:?}");
        assert_eq!(
            rows[0].session_id,
            Some(session),
            "{root} {kind:?}: {rows:?}"
        );
        assert_eq!(
            rows[0].detail["named_by_tool_use_id"], tool_use_id,
            "{root} {kind:?}: {rows:?}"
        );
    }
}

fn both_named(events: &[ChangeEvent]) -> bool {
    !named(events, ChangeKind::Commit).is_empty() && !named(events, ChangeKind::Push).is_empty()
}

#[tokio::test]
async fn ref_authors_commit_and_push_from_a_linked_worktree_name_the_session_that_ran_them()
-> anyhow::Result<()> {
    let repo = repo().await?;
    repo.write(".gitignore", "target/\nnode_modules/\n.claude/worktrees/\n")?;
    repo.git(&["commit", "-qam", "worktrees are not tracked"])
        .await?;
    let _remote = with_remote(&repo).await?;
    let tree = format!("{}/.claude/worktrees/reminders", repo.root);
    repo.git(&["worktree", "add", "-q", "-b", "fix/blocks", &tree])
        .await?;
    let Some(db) = db(&repo.root).await? else {
        return Ok(());
    };
    let pool = db.persist.pool().clone();
    let author = session(&pool, db.project_id, Some(&repo.root)).await?;
    let bystander = session(&pool, db.project_id, Some(&repo.root)).await?;
    running_command(&pool, &db, bystander, &deploy_command(&repo.root), 60).await?;
    let ran = running_command(
        &pool,
        &db,
        author,
        &format!(
            "cd {tree} && git add -A src && git commit -q -F - <<'EOF'\nchange made in the worktree\nEOF\ngit fetch -q origin && git rebase -q origin/main && git push -q origin HEAD:main"
        ),
        1,
    )
    .await?;
    let main_watch = watching(&db, &repo, quick(true)).await?;
    let tree_watch = watching_root(&db, &tree, quick(true)).await?;
    let git = Git::new(tree.clone());
    std::fs::write(git.absolute("src/a.txt"), "changed in the worktree")?;
    git.run(&["add", "-A", "src"]).await?;
    git.run(&["commit", "-q", "-m", "change made in the worktree"])
        .await?;
    git.run(&["push", "-q", "origin", "HEAD:main"]).await?;
    for root in [&repo.root, &tree] {
        let seen = wait_for(&db, root, "the commit and push authors", both_named).await?;
        assert_ran_by(&seen, root, author, ran);
    }
    tree_watch.token.cancel();
    tokio::time::timeout(StdDuration::from_secs(10), tree_watch.handle).await??;
    stop(main_watch, db).await
}

#[tokio::test]
async fn ref_authors_long_compound_command_beats_a_bystander_naming_the_checkout()
-> anyhow::Result<()> {
    let repo = repo().await?;
    let _remote = with_remote(&repo).await?;
    let Some(db) = db(&repo.root).await? else {
        return Ok(());
    };
    let pool = db.persist.pool().clone();
    let author = session(&pool, db.project_id, Some(&repo.root)).await?;
    let bystander = session(&pool, db.project_id, Some(&repo.root)).await?;
    running_command(&pool, &db, bystander, &deploy_command(&repo.root), 120).await?;
    let ran = running_command(
        &pool,
        &db,
        author,
        "scripts/cx nextest run -p mike-fleet && git add -A src && git commit -qm 'tests pass' && git push -q origin main",
        90,
    )
    .await?;
    let running = watching(&db, &repo, quick(true)).await?;
    repo.write("src/a.txt", "after the tests")?;
    repo.git(&["add", "-A", "src"]).await?;
    repo.git(&["commit", "-qm", "tests pass"]).await?;
    repo.git(&["push", "-q", "origin", "main"]).await?;
    let seen = wait_for(&db, &repo.root, "the commit and push authors", both_named).await?;
    assert_ran_by(&seen, &repo.root, author, ran);
    stop(running, db).await
}
