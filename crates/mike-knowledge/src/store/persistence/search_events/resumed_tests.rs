use uuid::Uuid;

use super::resumed_fixture_tests::{ANSWER, Process};

const QUERY: &str = "when does the tide turn";

fn reply() -> String {
    format!("The seconds are in {ANSWER}.")
}

#[tokio::test]
async fn lookup_of_a_resumed_session_is_recorded_under_the_session_that_asked_and_credited_there()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let harbour = process.session().await?;
    process.probe(&process.startup, 300).await?;
    let asking = process.request(&harbour, 60).await?;
    process.background_task(asking).await?;
    process.turn(asking, &reply()).await?;

    let event = process.lookup(QUERY, 0).await?;
    process.pass().await?;

    assert_eq!(
        process.fixture.event(event).await?,
        (Some(harbour.id), Some(asking))
    );
    assert_eq!(process.fixture.used(event).await?.0, [ANSWER]);
    process.fixture.cleanup().await
}

#[tokio::test]
async fn lookup_from_a_process_that_only_sent_its_startup_probe_counts_as_unattributed()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    process.probe(&process.startup, 60).await?;

    let event = process.lookup(QUERY, 0).await?;
    process.pass().await?;

    assert_eq!(process.fixture.event(event).await?, (None, None));
    assert_eq!(
        process.unattributed().await?,
        [(event, process.startup.uuid, false)]
    );
    process.fixture.cleanup().await
}

#[tokio::test]
async fn same_query_in_one_process_moving_between_sessions_stays_with_each_asking_request()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let (harbour, garden) = (process.session().await?, process.session().await?);
    process.probe(&process.startup, 500).await?;
    let first = process.request(&harbour, 300).await?;
    process.background_task(first).await?;
    let between = process.request(&garden, 200).await?;
    process.call(between, QUERY).await?;
    let from_garden = process.lookup(QUERY, 190).await?;
    let second = process.request(&harbour, 100).await?;
    process.turn(second, &reply()).await?;

    let from_second = process.lookup(QUERY, 90).await?;
    assert_eq!(
        process.fixture.event(from_second).await?,
        (Some(harbour.id), Some(second)),
        "its call is not captured yet"
    );
    process.call(first, QUERY).await?;
    let from_first = process.lookup(QUERY, 290).await?;
    process.call(second, QUERY).await?;
    process.pass().await?;

    let events = &process.fixture;
    assert_eq!(
        events.event(from_first).await?,
        (Some(harbour.id), Some(first)),
        "a result that arrives late stays with the turn that asked"
    );
    assert_eq!(
        events.event(from_garden).await?,
        (Some(garden.id), Some(between))
    );
    assert_eq!(
        events.event(from_second).await?,
        (Some(harbour.id), Some(second))
    );
    assert_eq!(events.used(from_second).await?.0, [ANSWER]);
    assert_eq!(events.used(from_garden).await?.0, Vec::<String>::new());
    process.fixture.cleanup().await
}

#[tokio::test]
async fn lookup_is_moved_to_the_resumed_session_once_its_background_task_names_the_process()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let report = process.session().await?;
    let before = process.request(&process.startup, 900).await?;
    process.turn(before, "The brief.").await?;
    let left = process.request(&process.startup, 420).await?;
    let asking = process.request(&report, 60).await?;
    process.turn(asking, &reply()).await?;

    let soon = process.lookup(QUERY, 50).await?;
    assert_eq!(
        process.fixture.event(soon).await?,
        (Some(process.startup.id), Some(left))
    );
    process.background_task(asking).await?;

    assert_eq!(process.pass().await?, 1);
    assert_eq!(
        process.fixture.event(soon).await?,
        (Some(report.id), Some(asking))
    );
    assert_eq!(process.fixture.used(soon).await?.0, [ANSWER]);
    assert_eq!(process.pass().await?, 0);
    process.fixture.cleanup().await
}

#[tokio::test]
async fn lookup_whose_sessions_were_quiet_for_ten_minutes_is_recorded_under_no_session()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    process.request(&process.startup, 700).await?;
    let quiet = process.lookup(QUERY, 0).await?;
    let within = process.lookup("which lamps", 105).await?;

    assert_eq!(process.fixture.event(quiet).await?, (None, None));
    assert_eq!(
        process.fixture.event(within).await?.0,
        Some(process.startup.id)
    );
    process.fixture.cleanup().await
}

#[tokio::test]
async fn lookup_with_no_link_takes_the_session_whose_call_no_other_process_answers_for()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let (harbour, elsewhere) = (process.session().await?, process.session().await?);
    process.probe(&process.startup, 300).await?;
    let asking = process.request(&harbour, 60).await?;
    process.call(asking, QUERY).await?;
    let theirs = process.request(&elsewhere, 30).await?;
    process.call(theirs, QUERY).await?;
    let own = process.lookup_by(&elsewhere, QUERY, 20).await?;

    let event = process.lookup(QUERY, 10).await?;
    let unnamed = process
        .fixture
        .record_asked((None, process.ago(5)), QUERY, &[ANSWER])
        .await?;
    process.pass().await?;

    assert_eq!(
        process.fixture.event(unnamed).await?,
        (Some(elsewhere.id), Some(theirs)),
        "a lookup that names no caller takes the newest call, answered or not"
    );
    assert_eq!(
        process.fixture.event(own).await?,
        (Some(elsewhere.id), Some(theirs))
    );
    assert_eq!(
        process.fixture.event(event).await?,
        (Some(harbour.id), Some(asking))
    );
    process.fixture.cleanup().await
}

#[tokio::test]
async fn lookup_made_by_an_asks_investigator_stays_with_the_session_that_asked()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let (harbour, investigator) = (process.session().await?, process.session().await?);
    process.started_by_ask(&investigator).await?;
    process.probe(&process.startup, 300).await?;
    let asking = process.request(&harbour, 60).await?;
    process.background_task(asking).await?;
    let searching = process.request(&investigator, 30).await?;
    process.call(searching, QUERY).await?;

    let event = process.lookup(QUERY, 20).await?;
    process.pass().await?;

    assert_eq!(
        process.fixture.event(event).await?,
        (Some(harbour.id), Some(asking))
    );
    process.fixture.cleanup().await
}

#[tokio::test]
async fn process_startup_session_reads_the_id_from_a_tasks_folder_only() -> anyhow::Result<()> {
    let process = Process::started().await?;
    let id = Uuid::new_v4();
    let read: Vec<Option<Uuid>> = sqlx::query_scalar(
        "SELECT agents.process_startup_session(p.path)
           FROM unnest($1::text[]) WITH ORDINALITY AS p(path, at) ORDER BY p.at",
    )
    .bind(vec![
        format!("/tmp/claude-1000/-srv-garden/{id}/tasks/b2.output"),
        format!("/private/tmp/claude-501/-Users-u-garden/{id}/tasks/b2.output"),
        format!("/tmp/claude-1000/-srv-garden/{id}/scratchpad/tasks/b2.output"),
        "/tmp/claude-1000/x/tasks/b2.output".to_owned(),
    ])
    .fetch_all(process.fixture.handle.pool())
    .await?;

    assert_eq!(read, [Some(id), Some(id), None, None]);
    process.fixture.cleanup().await
}
