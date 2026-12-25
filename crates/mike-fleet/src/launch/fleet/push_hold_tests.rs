use std::path::PathBuf;

use uuid::Uuid;

use crate::launch::fleet::commit::{CommitReport, CommitRequest, commit};
use crate::launch::fleet::commit_tests::{NO_DB, scratch_def, scratch_repo};
use crate::launch::fleet::definition::FleetDefinition;
use crate::launch::fleet::push::git_said;
use crate::launch::fleet::seated::Seated;

const MINE: Uuid = Uuid::from_u128(71);
const THEIRS: Uuid = Uuid::from_u128(72);
const COORDINATOR: Uuid = Uuid::from_u128(73);

struct Fleet {
    checkout: tempfile::TempDir,
    origin: tempfile::TempDir,
    def: FleetDefinition,
    seated: Seated,
}

async fn said(dir: &std::path::Path, args: &[&str]) -> anyhow::Result<String> {
    git_said(&dir.to_string_lossy(), args)
        .await
        .map_err(|why| anyhow::anyhow!("git {args:?}: {why}"))
}

impl Fleet {
    async fn with_an_origin() -> anyhow::Result<Self> {
        let origin = tempfile::tempdir()?;
        said(origin.path(), &["init", "-q", "--bare", "-b", "main"]).await?;
        let (checkout, repo) = scratch_repo().await?;
        let url = origin.path().to_string_lossy().into_owned();
        said(checkout.path(), &["remote", "add", "origin", &url]).await?;
        said(checkout.path(), &["push", "-q", "origin", "main"]).await?;
        Ok(Self {
            checkout,
            origin,
            def: scratch_def(&repo),
            seated: Seated::default()
                .worker("M", MINE, "db-dev-M")
                .worker("T", THEIRS, "db-dev-T")
                .with_everything(COORDINATOR, "coordinator"),
        })
    }

    async fn asks(&self, request: CommitRequest) -> CommitReport {
        commit(&self.def, &self.seated, &request, NO_DB).await
    }

    async fn commits(&self, session: Uuid, push: Option<bool>) -> anyhow::Result<CommitReport> {
        let folder = if session == MINE { "mine" } else { "theirs" };
        let file: PathBuf = self.checkout.path().join(folder).join("work.txt");
        std::fs::write(file, Uuid::new_v4().to_string())?;
        let report = self
            .asks(CommitRequest {
                session,
                message: "feat: a slice".into(),
                push,
                ..CommitRequest::default()
            })
            .await;
        anyhow::ensure!(report.refused.is_none(), "{report:?}");
        Ok(report)
    }

    async fn pushes(&self, session: Uuid, named: &str) -> CommitReport {
        self.asks(CommitRequest {
            session,
            push_commit: Some(named.to_owned()),
            ..CommitRequest::default()
        })
        .await
    }

    async fn origin_has(&self, sha: &str) -> bool {
        said(
            self.origin.path(),
            &["merge-base", "--is-ancestor", sha, "main"],
        )
        .await
        .is_ok()
    }
}

fn sha_of(report: &CommitReport) -> anyhow::Result<String> {
    report
        .sha
        .clone()
        .ok_or_else(|| anyhow::anyhow!("no commit: {report:?}"))
}

fn held_words(report: &CommitReport) -> &str {
    report.push_held.as_deref().unwrap_or_default()
}

#[tokio::test]
async fn commit_without_a_push_says_it_is_not_pushed_and_how_to_push_it() -> anyhow::Result<()> {
    let fleet = Fleet::with_an_origin().await?;
    let held = fleet.commits(MINE, Some(false)).await?;
    let sha = sha_of(&held)?;
    assert!(!held.pushed && held.push_error.is_none(), "{held:?}");
    let words = held_words(&held);
    assert!(words.contains("is not pushed"), "{words}");
    assert!(
        words.contains(&format!("fleet_commit and push_commit \"{sha}\"")),
        "{words}"
    );
    assert!(!fleet.origin_has(&sha).await);

    let pushed = fleet.pushes(MINE, &sha).await;
    assert!(pushed.pushed && pushed.push_held.is_none(), "{pushed:?}");
    assert_eq!(pushed.sha.as_deref(), Some(sha.as_str()));
    assert!(fleet.origin_has(&sha).await);
    assert_eq!(held.committed_sha(), Some(sha.as_str()));
    assert_eq!(pushed.committed_sha(), None, "a push commits nothing");
    assert!(fleet.pushes(MINE, &sha[..12]).await.pushed);

    let next = fleet.commits(MINE, None).await?;
    assert!(next.pushed && fleet.origin_has(&sha_of(&next)?).await);
    Ok(())
}

#[tokio::test]
async fn commit_of_a_peer_does_not_push_the_held_commit_beneath_it() -> anyhow::Result<()> {
    let fleet = Fleet::with_an_origin().await?;
    let held = sha_of(&fleet.commits(MINE, Some(false)).await?)?;
    let peers = fleet.commits(THEIRS, None).await?;
    let above = sha_of(&peers)?;
    assert!(!peers.pushed && peers.push_error.is_none(), "{peers:?}");
    let words = held_words(&peers);
    assert!(
        words.contains("of task M is beneath it") && words.contains(&held),
        "{words}"
    );
    assert!(!fleet.origin_has(&held).await && !fleet.origin_has(&above).await);

    let not_theirs = fleet.pushes(THEIRS, &held).await;
    assert!(
        not_theirs
            .refused
            .as_deref()
            .is_some_and(|why| why.contains("waits for the review of task M")),
        "{not_theirs:?}"
    );
    assert!(!fleet.pushes(THEIRS, &above).await.pushed);
    assert!(!fleet.origin_has(&held).await);

    assert!(fleet.pushes(MINE, &held).await.pushed);
    assert!(fleet.origin_has(&above).await);
    Ok(())
}

#[tokio::test]
async fn push_commit_sends_the_reviewed_fix_and_stops_below_a_peers_held_commit()
-> anyhow::Result<()> {
    let fleet = Fleet::with_an_origin().await?;
    let refused_by_review = sha_of(&fleet.commits(MINE, Some(false)).await?)?;
    let fixed = sha_of(&fleet.commits(MINE, Some(false)).await?)?;
    let theirs = sha_of(&fleet.commits(THEIRS, Some(false)).await?)?;

    let pushed = fleet.pushes(MINE, &fixed).await;
    assert!(pushed.pushed, "{pushed:?}");
    assert!(fleet.origin_has(&refused_by_review).await && fleet.origin_has(&fixed).await);
    assert!(!fleet.origin_has(&theirs).await);

    let by_the_coordinator = fleet.pushes(COORDINATOR, &theirs).await;
    assert!(by_the_coordinator.pushed, "{by_the_coordinator:?}");
    assert!(fleet.origin_has(&theirs).await);
    Ok(())
}

#[tokio::test]
async fn push_commit_that_fails_below_a_held_commit_leaves_the_branch_to_mike() -> anyhow::Result<()>
{
    let fleet = Fleet::with_an_origin().await?;
    let mine = sha_of(&fleet.commits(MINE, Some(false)).await?)?;
    fleet.commits(THEIRS, Some(false)).await?;
    let nowhere = fleet.origin.path().join("nowhere.git");
    let url = nowhere.to_string_lossy().into_owned();
    said(
        fleet.checkout.path(),
        &["remote", "set-url", "origin", &url],
    )
    .await?;
    let failed = fleet.pushes(MINE, &mine).await;
    assert!(!failed.pushed && failed.push_error.is_some(), "{failed:?}");
    assert!(held_words(&failed).contains("of task T above it"));
    Ok(())
}

#[tokio::test]
async fn push_commit_refuses_what_is_not_a_commit_of_the_branch() -> anyhow::Result<()> {
    let fleet = Fleet::with_an_origin().await?;
    for named in ["--tags", "", "no-such-commit"] {
        let refused = fleet.pushes(MINE, named).await;
        assert!(
            refused
                .refused
                .as_deref()
                .is_some_and(|why| why.contains("is not a commit of the fleet's branch `main`")),
            "{named}: {refused:?}"
        );
    }
    let stranger = fleet.pushes(Uuid::from_u128(99), "HEAD").await;
    assert!(stranger.refused.is_some_and(|why| why.contains("no seat")));
    let silent = fleet
        .asks(CommitRequest {
            session: MINE,
            ..CommitRequest::default()
        })
        .await;
    assert!(
        silent
            .refused
            .is_some_and(|why| why.contains("give a `message`"))
    );
    Ok(())
}
