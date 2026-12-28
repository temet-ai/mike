use super::*;
use crate::launch::fleet::commit_landed::tests::{Fixture, RUN, SEAT, fixture};
use crate::launch::fleet::commit_tests::scratch_repo;
use crate::store::persistence::launch_repo::LaunchPersist as _;

const UNKNOWN: &str = "mike could not read who made the commits";

struct Told {
    coordinator: Vec<String>,
    seat: Vec<String>,
}

async fn mails(f: &Fixture, to: Uuid) -> anyhow::Result<Vec<String>> {
    let sent = f
        .persist
        .launch()
        .fetch_for_session_with_activity(to)
        .await?;
    Ok(sent.inbox.into_iter().map(|m| m.row.body).collect())
}

async fn told(f: &Fixture, coordinator: Uuid) -> anyhow::Result<Told> {
    Ok(Told {
        coordinator: mails(f, coordinator).await?,
        seat: mails(f, f.session).await?,
    })
}

async fn a_fleet_with_control(f: &Fixture, coordinator: Uuid) -> anyhow::Result<FleetDefinition> {
    for session in [f.session, coordinator] {
        f.persist
            .launch()
            .ensure_session_exists(&session.to_string())
            .await?;
    }
    let mut def = f.def.clone();
    def.gate.command = "make check".into();
    def.coordinator.session = Some(coordinator.to_string());
    if let Some(task) = def.tasks.get_mut("M") {
        task.seat = Some(SEAT.into());
        task.session = Some(f.session.to_string());
    }
    Ok(def)
}

async fn gate_failed_at(f: &Fixture, def: &FleetDefinition, sha: &str, waits: &[Duration]) {
    let target = Target {
        commit: sha.to_owned(),
        pushed: false,
        slot: f.dir.path().to_owned(),
    };
    let failure = ("mine/a.txt: broken", Path::new("/gate.log"));
    tell(
        (&f.persist, def, RUN),
        &target,
        failure,
        &BTreeSet::new(),
        waits,
    )
    .await;
}

async fn while_unknown_only_the_coordinator_is_told(
    f: &Fixture,
    (def, coordinator): (&FleetDefinition, Uuid),
    sha: &str,
) -> anyhow::Result<()> {
    f.hide_the_record().await?;
    gate_failed_at(f, def, sha, &[]).await;
    let told = told(f, coordinator).await?;
    let [only] = &told.coordinator[..] else {
        anyhow::bail!("one mail to the coordinator: {:?}", told.coordinator);
    };
    assert!(
        only.contains(UNKNOWN) && only.contains(&sha[..10]),
        "{only}"
    );
    assert!(!only.contains("PRE-EXISTING"), "{only}");
    assert!(told.seat.is_empty(), "{:?}", told.seat);
    Ok(())
}

async fn told_once_it_is_known(
    f: &Fixture,
    (def, coordinator): (&FleetDefinition, Uuid),
    sha: &str,
) -> anyhow::Result<Told> {
    let waits = [Duration::from_millis(10); 200];
    let (shown, ()) = tokio::join!(f.show_the_record(), gate_failed_at(f, def, sha, &waits));
    shown?;
    told(f, coordinator).await
}

#[tokio::test]
async fn a_failed_gate_names_nobody_while_the_makers_are_unknown_and_the_seat_once_they_are_known()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let sha = f.commit(RUN).await?.sha.unwrap_or_default();
    let coordinator = Uuid::new_v4();
    let def = a_fleet_with_control(&f, coordinator).await?;
    while_unknown_only_the_coordinator_is_told(&f, (&def, coordinator), &sha).await?;

    let known = told_once_it_is_known(&f, (&def, coordinator), &sha).await?;
    let named = format!("by {SEAT}");
    let naming = |text: &str| {
        known
            .coordinator
            .iter()
            .filter(|m| m.contains(text))
            .count()
    };
    assert_eq!(known.coordinator.len(), 2, "{:?}", known.coordinator);
    assert_eq!((naming(UNKNOWN), naming(&named)), (1, 1));
    assert_eq!(known.seat.len(), 1, "{:?}", known.seat);
    assert!(known.seat[0].contains("Your commit"), "{:?}", known.seat);
    f.db.cleanup().await
}

#[tokio::test]
async fn commits_git_cannot_list_are_unknown_and_an_empty_range_is_empty() -> anyhow::Result<()> {
    let (_dir, repo) = scratch_repo().await?;
    let nothing_new = commits_since(&repo, Some("HEAD"), "HEAD").await?;
    assert_eq!(nothing_new, Vec::<String>::new());
    assert!(commits_since(&repo, None, "no-such-commit").await.is_err());
    let def = FleetDefinition {
        repo,
        ..FleetDefinition::default()
    };
    let blamed = blame_with((None, None), &def, None, "no-such-commit", "broken").await;
    assert!(blamed.is_err(), "{blamed:?}");
    Ok(())
}
