use uuid::Uuid;

use super::{Caller, Scope, Since, changes};
use crate::change_record::ChangeKind;
use crate::store::persistence::change_record::test_seed;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::test_support::{TestDb, seed_project};

#[tokio::test]
async fn changes_since_a_commit_as_the_watcher_records_it_start_at_that_commit()
-> anyhow::Result<()> {
    let Some(bootstrap) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = bootstrap.acquire().await?;
    let handle = db.persist().await?;
    let checkout = format!("/work/since-commit-{}", Uuid::new_v4());
    let project = seed_project(handle.pool(), &checkout).await?;
    let me = test_seed::session(handle.pool(), project, None).await?;
    let mut commit = test_seed::event(project, ChangeKind::Commit, &["src/a.rs"]);
    commit.checkout.clone_from(&checkout);
    commit.after_sha = None;
    commit.detail = serde_json::json!({"sha": "0123456789abcdef0123456789abcdef01234567"});
    let mut edit = test_seed::event(project, ChangeKind::Edit, &["src/b.rs"]);
    edit.checkout.clone_from(&checkout);
    let recorded_again = commit.clone();
    handle
        .fleet()
        .insert_change_events(&[commit, edit, recorded_again])
        .await?;
    let caller = Caller {
        session_id: me,
        checkout,
        in_fleet: false,
        task_files: Vec::new(),
    };
    let since = Since::Commit("0123456789".to_owned());
    let answer = changes(&handle, &caller, &since, &Scope::All).await?;
    let commits: Vec<Option<&str>> = answer.lines.iter().map(|l| l.commit.as_deref()).collect();
    assert_eq!(commits.len(), 2, "{answer:?}");
    assert!(commits.contains(&Some("01234567")), "{answer:?}");
    db.cleanup().await
}
