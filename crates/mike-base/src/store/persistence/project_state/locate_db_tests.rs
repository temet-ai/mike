use chrono::{Duration, Utc};
use uuid::Uuid;

use super::fixture::Fixture;
use super::write::AddedLocation;

async fn located(fx: &Fixture, path: &str) -> anyhow::Result<Option<Uuid>> {
    Ok(fx
        .handle
        .locate_path(fx.machine, path)
        .await?
        .map(|found| found.location_uuid))
}

#[tokio::test]
async fn locate_deepest_location_wins() -> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let project = fx.project("deep").await?;
    let outer = fx.location(project, &fx.root("deep/repo")).await?;
    let inner = fx.location(project, &fx.root("deep/repo/wt")).await?;

    assert_eq!(located(&fx, &fx.root("deep/repo/src")).await?, Some(outer));
    assert_eq!(located(&fx, &fx.root("deep/repo/wt")).await?, Some(inner));
    assert_eq!(
        located(&fx, &fx.root("deep/repo/wt/src/x")).await?,
        Some(inner)
    );
    let found = fx
        .handle
        .locate_path(fx.machine, &fx.root("deep/repo/wt/src"))
        .await?
        .ok_or_else(|| anyhow::anyhow!("nothing located"))?;
    assert_eq!(found.project_id, project);
    assert!(!found.holds_projects);
    Ok(())
}

#[tokio::test]
async fn locate_component_boundary_repo_two_is_not_under_repo() -> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let project = fx.project("boundary").await?;
    let repo = fx.location(project, &fx.root("b/repo")).await?;

    assert_eq!(located(&fx, &fx.root("b/repo-two")).await?, None);
    assert_eq!(located(&fx, &fx.root("b/repo-two/src")).await?, None);
    assert_eq!(located(&fx, &fx.root("b/repo/src")).await?, Some(repo));
    assert_eq!(
        located(&fx, &format!("{}/", fx.root("b/repo"))).await?,
        Some(repo)
    );
    Ok(())
}

#[tokio::test]
async fn locate_container_matches_only_its_root() -> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let outer_project = fx.project("container").await?;
    let inner_project = fx.project("held").await?;
    let container = fx.location(outer_project, &fx.root("c/work")).await?;
    let held = fx.location(inner_project, &fx.root("c/work/held")).await?;
    let home = fx
        .handle
        .ensure_home_location(fx.machine, &fx.root("c/home"))
        .await?
        .ok_or_else(|| anyhow::anyhow!("no machine home location"))?;

    assert_eq!(located(&fx, &fx.root("c/work/other")).await?, None);
    let exact = fx
        .handle
        .locate_path(fx.machine, &fx.root("c/work"))
        .await?
        .ok_or_else(|| anyhow::anyhow!("container root not located"))?;
    assert_eq!(exact.location_uuid, container);
    assert!(exact.holds_projects);
    assert_eq!(located(&fx, &fx.root("c/work/held/src")).await?, Some(held));
    assert_eq!(located(&fx, &fx.root("c/home")).await?, Some(home));
    assert_eq!(located(&fx, &fx.root("c/home/notes")).await?, None);
    Ok(())
}

#[tokio::test]
async fn locate_root_on_other_machine_is_ignored() -> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let project = fx.project("remote").await?;
    let remote = fx
        .location_on(fx.other_machine, project, &fx.root("o/repo"))
        .await?;

    assert_eq!(located(&fx, &fx.root("o/repo/src")).await?, None);
    assert_eq!(located(&fx, &fx.root("o/repo")).await?, None);
    let there = fx
        .handle
        .locate_path(fx.other_machine, &fx.root("o/repo/src"))
        .await?
        .map(|found| found.location_uuid);
    assert_eq!(there, Some(remote));
    Ok(())
}

struct IndexLayout {
    repo: Uuid,
    worktree: Uuid,
    container: Uuid,
    held: Uuid,
    folder: Uuid,
    repository: Uuid,
    in_repository: Uuid,
    home: Uuid,
    tie: Uuid,
}

async fn folder_of_repositories(fx: &Fixture, project: i64) -> anyhow::Result<Uuid> {
    let origins = ["example.com/made-up/api".to_string()];
    fx.handle
        .add_location_holding(project, fx.machine, &fx.root("idx/atlas"), Some(&origins))
        .await?
        .location()
        .ok_or_else(|| anyhow::anyhow!("no location for the folder of repositories"))
}

async fn holding_repository(
    fx: &Fixture,
    project: i64,
    held_project: i64,
) -> anyhow::Result<(Uuid, Uuid)> {
    let repository = fx.location(project, &fx.root("idx/shelf")).await?;
    let held = fx
        .location(held_project, &fx.root("idx/shelf/inner"))
        .await?;
    fx.handle
        .set_location_origin(repository, "example.com/made-up/shelf")
        .await?;
    Ok((repository, held))
}

async fn home_with_a_remote(fx: &Fixture) -> anyhow::Result<Uuid> {
    let home = fx
        .handle
        .ensure_home_location(fx.machine, &fx.root("idx/home"))
        .await?
        .ok_or_else(|| anyhow::anyhow!("no machine home location"))?;
    fx.handle
        .set_location_origin(home, "example.com/made-up/home")
        .await?;
    Ok(home)
}

async fn locations_that_do_not_count(fx: &Fixture, project: i64) -> anyhow::Result<()> {
    let gone = fx.location(project, &fx.root("idx/repo/gone")).await?;
    sqlx::query("UPDATE projects.locations SET gone_at = now() WHERE location_uuid = $1")
        .bind(gone)
        .execute(fx.handle.pool())
        .await?;
    fx.location_on(fx.other_machine, project, &fx.root("idx/repo/remote"))
        .await?;
    Ok(())
}

async fn index_layout(fx: &Fixture) -> anyhow::Result<IndexLayout> {
    let repo_project = fx.project("idx-repo").await?;
    let box_project = fx.project("idx-box").await?;
    let held_project = fx.project("idx-held").await?;
    let repo = fx.location(repo_project, &fx.root("idx/repo")).await?;
    let worktree = fx.location(repo_project, &fx.root("idx/repo/wt")).await?;
    let container = fx.location(box_project, &fx.root("idx/box")).await?;
    let held = fx.location(held_project, &fx.root("idx/box/inner")).await?;
    let folder = folder_of_repositories(fx, box_project).await?;
    let (repository, in_repository) = holding_repository(fx, box_project, held_project).await?;
    let home = home_with_a_remote(fx).await?;
    let tie_a = fx.location(repo_project, &fx.root("idx/tie")).await?;
    let tie_b = fx
        .location(repo_project, &format!("{}/", fx.root("idx/tie")))
        .await?;
    locations_that_do_not_count(fx, held_project).await?;
    Ok(IndexLayout {
        repo,
        worktree,
        container,
        held,
        folder,
        repository,
        in_repository,
        home,
        tie: tie_a.min(tie_b),
    })
}

#[tokio::test]
async fn location_index_matches_sql_function() -> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let at = index_layout(&fx).await?;
    fx.handle.reload_location_index().await?;
    let index = fx.handle.location_index();
    let r = |rel: &str| fx.root(rel);
    let cases: Vec<(String, Option<String>, Option<Uuid>)> = vec![
        (r("idx/repo"), None, Some(at.repo)),
        (format!("{}/", r("idx/repo")), None, Some(at.repo)),
        (r("idx/repo/src/a"), None, Some(at.repo)),
        (r("idx/repo/wt/src"), None, Some(at.worktree)),
        (r("idx/repo-two"), None, None),
        (r("idx/repo/gone/x"), None, Some(at.repo)),
        (r("idx/repo/remote/x"), None, Some(at.repo)),
        (r("idx/box"), None, Some(at.container)),
        (r("idx/box/other"), None, None),
        (r("idx/box/inner/src"), None, Some(at.held)),
        (r("idx/atlas"), None, Some(at.folder)),
        (r("idx/atlas/api"), None, None),
        (r("idx/shelf"), None, Some(at.repository)),
        (r("idx/shelf/field notes"), None, Some(at.repository)),
        (r("idx/shelf/inner/src"), None, Some(at.in_repository)),
        (r("idx/home"), None, Some(at.home)),
        (r("idx/home/notes"), None, None),
        (r("idx/tie/x"), None, Some(at.tie)),
        (
            r("idx/repo/wt/src"),
            Some(r("idx/repo/wt")),
            Some(at.worktree),
        ),
        (r("idx/repo/src"), Some(r("idx/repo/wt")), None),
        (
            r("idx/repo/src"),
            Some(format!("{}/", r("idx/repo"))),
            Some(at.repo),
        ),
        ("/elsewhere/x".to_string(), None, None),
    ];
    for (path, floor, expected) in &cases {
        let sql = fx.deepest(fx.machine, path, floor.as_deref()).await?;
        let memory = index
            .locate(path, floor.as_deref())
            .map(|found| found.location_uuid);
        assert_eq!(sql, *expected, "sql {path} floor {floor:?}");
        assert_eq!(memory, *expected, "index {path} floor {floor:?}");
    }
    Ok(())
}

#[tokio::test]
async fn child_registered_before_parent_parent_is_container() -> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let parent_project = fx.project("late-parent").await?;
    let child_project = fx.project("early-child").await?;
    let child = fx
        .handle
        .add_location(child_project, fx.machine, &fx.root("cp/parent/child"))
        .await?
        .location();
    let parent = fx
        .handle
        .add_location(parent_project, fx.machine, &fx.root("cp/parent"))
        .await?
        .location();

    assert!(child.is_some() && parent.is_some());
    assert_eq!(located(&fx, &fx.root("cp/parent/loose")).await?, None);
    assert_eq!(located(&fx, &fx.root("cp/parent")).await?, parent);
    assert_eq!(located(&fx, &fx.root("cp/parent/child/x")).await?, child);
    fx.handle.reload_location_index().await?;
    let indexed = fx
        .handle
        .location_index()
        .locate(&fx.root("cp/parent/loose"), None);
    assert_eq!(indexed, None);
    Ok(())
}

#[tokio::test]
async fn moving_last_child_away_parent_is_no_longer_container() -> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let parent_project = fx.project("mv-parent").await?;
    let child_project = fx.project("mv-child").await?;
    let parent = fx.location(parent_project, &fx.root("mv/parent")).await?;
    let child = fx
        .location(child_project, &fx.root("mv/parent/child"))
        .await?;
    let loose = fx.root("mv/parent/loose");
    assert_eq!(located(&fx, &loose).await?, None);

    sqlx::query("UPDATE projects.locations SET root_path = $2 WHERE location_uuid = $1")
        .bind(child)
        .bind(fx.root("mv/elsewhere/child"))
        .execute(fx.handle.pool())
        .await?;
    assert_eq!(located(&fx, &loose).await?, Some(parent));

    let second = fx
        .location(child_project, &fx.root("mv/parent/second"))
        .await?;
    assert_eq!(located(&fx, &loose).await?, None);
    sqlx::query("UPDATE projects.locations SET gone_at = $2 WHERE location_uuid = $1")
        .bind(second)
        .bind(Utc::now() - Duration::minutes(1))
        .execute(fx.handle.pool())
        .await?;
    assert_eq!(located(&fx, &loose).await?, Some(parent));
    Ok(())
}

#[tokio::test]
async fn add_location_transient_root_is_refused() -> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let project = fx.project("transient").await?;
    for root in [
        "/tmp/ps-transient/repo",
        "/home/u/.claude/.cache/tmp/claude-1000/-proj/s/scratchpad",
        "/home/u/.cache/uv/repo",
        "/home/u/.local/state/ask-kit/warm/cwd",
    ] {
        let added = fx.handle.add_location(project, fx.machine, root).await?;
        assert_eq!(added, AddedLocation::TransientRefused, "{root}");
    }
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM projects.locations WHERE project_id = $1")
            .bind(project)
            .fetch_one(fx.handle.pool())
            .await?;
    assert_eq!(count, 0);

    for root in [
        "/home/u/.local/state/temet-work/worktrees/x",
        "/home/u/.local/state/temet-work-eval/state/worktrees/x/1",
    ] {
        let kept = fx.handle.add_location(project, fx.machine, root).await?;
        assert!(matches!(kept, AddedLocation::Added(_)), "{root}: {kept:?}");
    }
    Ok(())
}

#[tokio::test]
async fn transient_predicate_matches_breakdown_sql() -> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let since = Utc::now() - Duration::hours(1);
    let until = Utc::now() + Duration::hours(1);
    for (path, transient) in super::transient::tests::CASES {
        let machine = Uuid::new_v4();
        crate::store::persistence::test_support::seed_machine(fx.handle.pool(), machine).await?;
        fx.session_on(Some(machine), Some(path), None).await?;
        let rows = fx
            .handle
            .session_breakdown(Some(machine), since, until)
            .await?;
        let reason = if transient {
            "transient_folder"
        } else {
            "other"
        };
        assert_eq!(rows.len(), 1, "{path}: {rows:?}");
        assert_eq!(rows[0].bucket, "unresolved", "{path}");
        assert_eq!(rows[0].reason, reason, "{path}");
    }
    Ok(())
}
