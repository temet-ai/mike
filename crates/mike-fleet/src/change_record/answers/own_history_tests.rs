use uuid::Uuid;

use super::{Caller, CheckVerdict, Scope, Since, changes, mine};
use crate::change_record::{ChangeKind, NewChangeEvent};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::change_record::test_seed;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::test_support::{TestDb, TestDbHandle, seed_project};

const OTHERS_CHANGES: usize = 500;

struct Busy {
    db: TestDbHandle,
    handle: PersistHandle,
    checkout: String,
    project: i64,
    me: Caller,
    other: i64,
}

impl Busy {
    async fn checkout() -> anyhow::Result<Option<Self>> {
        let Some(bootstrap) = TestDb::bootstrap().await? else {
            return Ok(None);
        };
        let db = bootstrap.acquire().await?;
        let handle = db.persist().await?;
        let checkout = format!("/work/own-history-{}", Uuid::new_v4());
        let project = seed_project(handle.pool(), &checkout).await?;
        let me = test_seed::session(handle.pool(), project, None).await?;
        let other = test_seed::session(handle.pool(), project, None).await?;
        Ok(Some(Self {
            db,
            handle,
            project,
            me: Caller {
                session_id: me,
                checkout: checkout.clone(),
                in_fleet: false,
                task_files: Vec::new(),
            },
            checkout,
            other,
        }))
    }

    fn event(&self, kind: ChangeKind, session: Option<i64>, path: &str) -> NewChangeEvent {
        let mut event = test_seed::event(self.project, kind, &[path]);
        event.checkout.clone_from(&self.checkout);
        event.session_id = session;
        event
    }

    async fn record(&self, events: &[NewChangeEvent]) -> anyhow::Result<()> {
        self.handle.fleet().insert_change_events(events).await?;
        Ok(())
    }

    async fn others_change_many_files(&self) -> anyhow::Result<()> {
        let events: Vec<NewChangeEvent> = (0..OTHERS_CHANGES)
            .map(|n| {
                self.event(
                    ChangeKind::ShellChange,
                    Some(self.other),
                    &format!("gen/{n}.rs"),
                )
            })
            .collect();
        self.record(&events).await
    }
}

#[tokio::test]
async fn mine_after_many_changes_by_others_does_not_call_an_older_check_newer_than_my_edit()
-> anyhow::Result<()> {
    let Some(busy) = Busy::checkout().await? else {
        return Ok(());
    };
    let mut check = busy.event(ChangeKind::Check, None, "src/mine.rs");
    check.detail = serde_json::json!({"passed": true});
    let edit = busy.event(ChangeKind::Edit, Some(busy.me.session_id), "src/mine.rs");
    busy.record(&[check.clone(), edit]).await?;
    let before = mine(&busy.handle, &busy.me).await?.check;
    assert!(!before.ran, "{before:?}");

    busy.others_change_many_files().await?;
    let after = mine(&busy.handle, &busy.me).await?.check;
    assert!(
        !after.ran && after.verdict.is_none() && after.last_change_at.is_some(),
        "the check is older than my edit: {after:?}"
    );

    busy.record(&[check]).await?;
    let checked = mine(&busy.handle, &busy.me).await?.check;
    assert_eq!(
        (checked.ran, checked.verdict),
        (true, Some(CheckVerdict::Passed))
    );
    busy.db.cleanup().await
}

#[tokio::test]
async fn changes_after_many_changes_by_others_still_know_which_files_are_mine() -> anyhow::Result<()>
{
    let Some(busy) = Busy::checkout().await? else {
        return Ok(());
    };
    busy.record(&[busy.event(ChangeKind::Edit, Some(busy.me.session_id), "src/mine.rs")])
        .await?;
    busy.others_change_many_files().await?;
    let newest = busy
        .handle
        .fleet()
        .newest_change_event(&busy.checkout)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no change was recorded"))?;
    busy.handle
        .fleet()
        .move_change_place(busy.me.session_id, &busy.checkout, newest)
        .await?;
    busy.record(&[busy.event(ChangeKind::Edit, Some(busy.other), "src/mine.rs")])
        .await?;
    let answer = changes(&busy.handle, &busy.me, &Since::Place, &Scope::Mine).await?;
    let paths: Vec<&str> = answer
        .lines
        .iter()
        .flat_map(|line| line.paths.iter().map(String::as_str))
        .collect();
    assert_eq!(paths, vec!["src/mine.rs"], "{answer:?}");
    busy.db.cleanup().await
}
