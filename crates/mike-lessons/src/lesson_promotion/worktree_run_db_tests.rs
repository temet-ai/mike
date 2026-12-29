use std::process::Command;

use super::super::model::MARKER;
use super::*;
use crate::store::persistence::lessons::NewLessonWrite;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::test_support::{TestDb, seed_machine, seed_project};

fn folder_a_checkout_may_live_in() -> PathBuf {
    let crate_dir = crate::test_paths::crate_dir();
    if !crate_dir.display().to_string().contains("/tmp/") {
        return crate_dir;
    }
    std::env::var_os("HOME").map_or(crate_dir, PathBuf::from)
}

fn git(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
    let output = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .current_dir(dir)
        .output()?;
    anyhow::ensure!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

struct Repository {
    checkout: PathBuf,
    live: [PathBuf; 2],
    gone: PathBuf,
}

fn repository_with_worktrees(parent: &Path) -> anyhow::Result<Repository> {
    let parent = parent.canonicalize()?;
    let checkout = parent.join("proj");
    std::fs::create_dir_all(&checkout)?;
    git(&checkout, &["init", "-q"])?;
    git(&checkout, &["commit", "-q", "--allow-empty", "-m", "start"])?;
    let inside = checkout.join(".claude/worktrees/inside");
    let beside = parent.join("beside");
    let gone = parent.join("gone");
    for worktree in [&inside, &beside, &gone] {
        let path = worktree.display().to_string();
        git(&checkout, &["worktree", "add", "-q", "--detach", &path])?;
    }
    std::fs::remove_dir_all(&gone)?;
    Ok(Repository {
        checkout,
        live: [inside, beside],
        gone,
    })
}

async fn standing_lesson(
    persist: &PersistHandle,
    machine: Uuid,
    checkout: &Path,
) -> anyhow::Result<i64> {
    let root = checkout.display().to_string();
    seed_machine(persist.pool(), machine).await?;
    let project_id = seed_project(persist.pool(), &root).await?;
    sqlx::query(
        "INSERT INTO projects.locations (project_id, machine_uuid, root_path, replacement_done_at)
         VALUES ($1, $2, $3, now())",
    )
    .bind(project_id)
    .bind(machine)
    .bind(&root)
    .execute(persist.pool())
    .await?;
    let lesson = persist
        .lessons()
        .create_lesson_with_topic(NewLessonWrite {
            project_id,
            kind: "correction",
            text: "Run the linter before each commit.",
            topic: None,
            source_turn_id: None,
            agent_id: None,
            session_db_id: None,
            request_id: None,
        })
        .await?;
    Ok(lesson.id)
}

#[tokio::test]
async fn standing_file_reaches_every_live_linked_worktree_and_leaves_with_the_last_lesson()
-> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = test_db.acquire().await?;
    let persist = db.persist().await?;
    let dir = tempfile::Builder::new()
        .prefix(".mike-worktree-run-")
        .tempdir_in(folder_a_checkout_may_live_in())?;
    let repository = repository_with_worktrees(dir.path())?;
    let environment = Environment {
        home: dir.path().join("home"),
        root: dir.path().join("root"),
        machine_uuid: Uuid::new_v4(),
    };
    let lesson = standing_lesson(&persist, environment.machine_uuid, &repository.checkout).await?;

    let first = promote(&persist, None, &environment, &Options::default()).await?;
    let body = std::fs::read_to_string(repository.checkout.join(STANDING_FILE))?;
    assert!(body.starts_with(MARKER));
    assert!(body.contains(&format!("[lesson:{lesson} rev:1]")));
    for worktree in &repository.live {
        let copy = std::fs::read_to_string(worktree.join(STANDING_FILE)).ok();
        assert_eq!(copy.as_ref(), Some(&body), "{}", worktree.display());
        git(worktree, &["diff", "--quiet"])?;
        git(worktree, &["check-ignore", "-q", STANDING_FILE])?;
    }
    assert!(!repository.gone.exists());
    assert_eq!(first.result["standing_worktrees"], 2);
    assert_eq!(first.result["standing_files"], 1);
    assert!(!first.has_conflicts, "{}", first.result["conflicts"]);
    let exclude = std::fs::read_to_string(repository.checkout.join(".git/info/exclude"))?;
    assert_eq!(exclude.lines().filter(|l| *l == STANDING_FILE).count(), 1);

    persist
        .lessons()
        .archive_lesson(lesson, "operator", None)
        .await?;
    let second = promote(&persist, None, &environment, &Options::default()).await?;
    for holder in repository.live.iter().chain([&repository.checkout]) {
        assert!(!holder.join(STANDING_FILE).exists(), "{}", holder.display());
    }
    assert_eq!(second.result["standing_worktrees"], 0);
    assert!(!second.has_conflicts, "{}", second.result["conflicts"]);
    db.cleanup().await
}

#[tokio::test]
async fn a_rules_folder_linked_outside_leaves_the_lesson_on_injection_and_writes_nothing()
-> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = test_db.acquire().await?;
    let persist = db.persist().await?;
    let dir = tempfile::Builder::new()
        .prefix(".mike-linked-rules-run-")
        .tempdir_in(folder_a_checkout_may_live_in())?;
    let checkout = dir.path().join("proj");
    let other = dir.path().join("other");
    std::fs::create_dir_all(checkout.join(".git"))?;
    std::fs::create_dir_all(checkout.join(".claude"))?;
    std::fs::create_dir(&other)?;
    std::os::unix::fs::symlink(&other, checkout.join(".claude/rules"))?;
    let environment = Environment {
        home: dir.path().join("home"),
        root: dir.path().join("root"),
        machine_uuid: Uuid::new_v4(),
    };
    let lesson = standing_lesson(&persist, environment.machine_uuid, &checkout).await?;

    let report = promote(&persist, None, &environment, &Options::default()).await?;

    assert!(!report.has_conflicts, "{}", report.result["conflicts"]);
    assert_eq!(report.result["standing_files"], 0);
    assert_eq!(std::fs::read_dir(&other)?.count(), 0);
    let routes = store::existing_routes(persist.pool()).await?;
    assert_eq!(routes.get(&lesson), Some(&LessonRoute::Injection));
    db.cleanup().await
}

#[tokio::test]
async fn rules_file_lesson_taken_out_is_not_written_again() -> anyhow::Result<()> {
    let test_db = TestDb::bootstrap()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let db = test_db.acquire().await?;
    let persist = db.persist().await?;
    let dir = tempfile::Builder::new()
        .prefix(".mike-taken-out-run-")
        .tempdir_in(folder_a_checkout_may_live_in())?;
    let checkout = dir.path().join("proj");
    std::fs::create_dir_all(checkout.join(".git"))?;
    let environment = Environment {
        home: dir.path().join("home"),
        root: dir.path().join("root"),
        machine_uuid: Uuid::new_v4(),
    };
    let lesson = standing_lesson(&persist, environment.machine_uuid, &checkout).await?;
    promote(&persist, None, &environment, &Options::default()).await?;
    assert!(checkout.join(STANDING_FILE).exists());

    sqlx::query("UPDATE memory.lesson_routes SET prompt_only_at = now() WHERE lesson_id = $1")
        .bind(lesson)
        .execute(persist.pool())
        .await?;
    for _ in 0..2 {
        promote(&persist, None, &environment, &Options::default()).await?;
        assert!(!checkout.join(STANDING_FILE).exists());
        let routes = store::existing_routes(persist.pool()).await?;
        assert_eq!(routes.get(&lesson), Some(&LessonRoute::Injection));
    }
    db.cleanup().await
}

#[tokio::test]
async fn the_report_names_a_replaced_file_and_its_copy() -> anyhow::Result<()> {
    let test_db = TestDb::bootstrap()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let db = test_db.acquire().await?;
    let persist = db.persist().await?;
    let dir = tempfile::Builder::new()
        .prefix(".mike-replaced-run-")
        .tempdir_in(folder_a_checkout_may_live_in())?;
    let checkout = dir.path().join("proj");
    std::fs::create_dir_all(checkout.join(".git"))?;
    let environment = Environment {
        home: dir.path().join("home"),
        root: dir.path().join("root"),
        machine_uuid: Uuid::new_v4(),
    };
    standing_lesson(&persist, environment.machine_uuid, &checkout).await?;
    let first = promote(&persist, None, &environment, &Options::default()).await?;
    assert!(!first.has_replaced, "{}", first.result["replaced"]);
    let standing = checkout.join(STANDING_FILE);
    let body = std::fs::read_to_string(&standing)?;
    let edited = format!("{body}my note\n");
    std::fs::write(&standing, &edited)?;

    let second = promote(&persist, None, &environment, &Options::default()).await?;

    assert!(second.has_replaced);
    assert!(!second.has_conflicts, "{}", second.result["conflicts"]);
    let replaced = &second.result["replaced"][standing.display().to_string()];
    assert_eq!(replaced["was"], "changed");
    assert_eq!(replaced["now"], "written again");
    let copy = replaced["old_text"].as_str().unwrap_or_default();
    assert_eq!(std::fs::read_to_string(copy)?, edited);
    assert_eq!(std::fs::read_to_string(&standing)?, body);
    let saved: Value = load_json(&environment.state_dir().join("latest.json"))?;
    assert_eq!(saved["replaced"], second.result["replaced"]);
    db.cleanup().await
}
