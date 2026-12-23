use chrono::{Duration, Utc};
use uuid::Uuid;

use super::{Caller, ChangesAnswer, Scope, Since, changes};
use crate::change_record::{ChangeKind, NewChangeEvent};
use crate::store::persistence::change_record::test_seed;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::test_support::{TestDb, seed_project};

const LATER_CHANGES: usize = 500;

fn paths_of(answer: &ChangesAnswer) -> Vec<&str> {
    answer
        .lines
        .iter()
        .flat_map(|line| line.paths.iter().map(String::as_str))
        .collect()
}

#[tokio::test]
async fn changes_since_a_time_with_more_than_500_events_start_at_that_time() -> anyhow::Result<()> {
    let Some(bootstrap) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = bootstrap.acquire().await?;
    let handle = db.persist().await?;
    let checkout = format!("/work/since-time-{}", Uuid::new_v4());
    let project = seed_project(handle.pool(), &checkout).await?;
    let me = test_seed::session(handle.pool(), project, None).await?;
    let new = test_seed::session(handle.pool(), project, None).await?;
    let other = test_seed::session(handle.pool(), project, None).await?;
    let changed = |path: String, minutes_ago: i64| {
        let mut event = test_seed::event(project, ChangeKind::Edit, &[path.as_str()]);
        event.checkout.clone_from(&checkout);
        event.session_id = Some(other);
        event.at = Utc::now() - Duration::minutes(minutes_ago);
        event
    };
    let mut events: Vec<NewChangeEvent> = vec![
        changed("src/long_before.rs".to_owned(), 10 * 60),
        changed("src/before.rs".to_owned(), 90),
        changed("src/mine.rs".to_owned(), 50),
    ];
    events.extend((0..LATER_CHANGES).map(|n| changed(format!("gen/{n}.rs"), 10)));
    handle.fleet().insert_change_events(&events).await?;

    let caller = |session_id: i64| Caller {
        session_id,
        checkout: checkout.clone(),
        in_fleet: false,
        task_files: ["mine", "before", "long_before"]
            .map(|name| format!("src/{name}.rs"))
            .to_vec(),
    };
    let since = Since::Time(Utc::now() - Duration::hours(1));
    let asked = changes(&handle, &caller(me), &since, &Scope::Mine).await?;
    assert_eq!(paths_of(&asked), vec!["src/mine.rs"], "{asked:?}");
    let first_look = changes(&handle, &caller(new), &Since::Place, &Scope::Mine).await?;
    assert_eq!(
        paths_of(&first_look),
        vec!["src/before.rs", "src/mine.rs"],
        "{first_look:?}"
    );
    db.cleanup().await
}
