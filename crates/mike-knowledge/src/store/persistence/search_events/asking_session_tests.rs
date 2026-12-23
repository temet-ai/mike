use super::resumed_fixture_tests::{ANSWER, Process};

const QUERY: &str = "when does the tide turn";

#[tokio::test]
async fn lookup_of_a_process_back_in_its_first_session_is_not_given_to_one_it_ran_before()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let harbour = process.session().await?;
    let resumed = process.request(&harbour, 5_000).await?;
    process.background_task(resumed).await?;
    let asking = process.request(&process.startup, 60).await?;
    process.request(&harbour, 40).await?;

    let event = process.lookup(QUERY, 0).await?;

    assert_eq!(
        process.fixture.event(event).await?,
        (Some(process.startup.id), Some(asking))
    );
    process.fixture.cleanup().await
}

#[tokio::test]
async fn lookup_answered_before_a_later_resume_keeps_its_request_and_its_credit()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let harbour = process.session().await?;
    let asking = process.request(&process.startup, 2_000).await?;
    process.turn(asking, &format!("It is in {ANSWER}.")).await?;
    process.request(&harbour, 1_990).await?;
    let event = process.lookup(QUERY, 1_980).await?;
    process.request(&process.startup, 1_970).await?;
    let resumed = process.request(&harbour, 60).await?;
    process.background_task(resumed).await?;

    process.pass().await?;

    assert_eq!(
        process.fixture.event(event).await?,
        (Some(process.startup.id), Some(asking))
    );
    assert_eq!(process.fixture.used(event).await?.0, [ANSWER]);
    process.fixture.cleanup().await
}

#[tokio::test]
async fn lookup_in_one_resumed_session_is_not_moved_to_the_session_resumed_next()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let (harbour, garden) = (process.session().await?, process.session().await?);
    process.probe(&process.startup, 2_100).await?;
    let asking = process.request(&harbour, 2_000).await?;
    process.background_task(asking).await?;
    process.turn(asking, &format!("It is in {ANSWER}.")).await?;
    process.request(&garden, 1_990).await?;
    let event = process.lookup(QUERY, 1_980).await?;
    process.request(&harbour, 1_970).await?;
    let resumed = process.request(&garden, 60).await?;
    process.background_task(resumed).await?;

    process.pass().await?;

    assert_eq!(
        process.fixture.event(event).await?,
        (Some(harbour.id), Some(asking))
    );
    assert_eq!(process.fixture.used(event).await?.0, [ANSWER]);
    process.fixture.cleanup().await
}

#[tokio::test]
async fn lookup_of_a_process_back_in_a_resumed_session_moves_there_with_its_next_task()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let harbour = process.session().await?;
    let resumed = process.request(&harbour, 5_000).await?;
    process.background_task(resumed).await?;
    process.request(&process.startup, 1_000).await?;
    let asking = process.request(&harbour, 560).await?;
    let event = process.lookup(QUERY, 550).await?;
    process.request(&harbour, 500).await?;
    let next = process.request(&harbour, 400).await?;
    process.background_task(next).await?;

    process.pass().await?;

    assert_eq!(
        process.fixture.event(event).await?,
        (Some(harbour.id), Some(asking))
    );
    process.fixture.cleanup().await
}

#[tokio::test]
async fn lookup_with_a_matching_call_stays_with_it_when_another_session_is_resumed_later()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let (harbour, garden) = (process.session().await?, process.session().await?);
    process.probe(&process.startup, 2_100).await?;
    let asking = process.request(&harbour, 2_000).await?;
    process.call(asking, QUERY).await?;
    process.request(&garden, 1_990).await?;
    let event = process.lookup(QUERY, 1_980).await?;
    let resumed = process.request(&garden, 60).await?;
    process.background_task(resumed).await?;

    process.pass().await?;

    assert_eq!(
        process.fixture.event(event).await?,
        (Some(harbour.id), Some(asking))
    );
    process.fixture.cleanup().await
}

#[tokio::test]
async fn lookup_goes_to_the_session_the_process_ran_last_and_not_to_one_it_left_hours_ago()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let (harbour, garden) = (process.session().await?, process.session().await?);
    let left = process.request(&garden, 9_000).await?;
    process.background_task(left).await?;
    let asking = process.request(&harbour, 60).await?;
    process.background_task(asking).await?;
    process.request(&garden, 40).await?;

    let event = process.lookup(QUERY, 20).await?;

    assert_eq!(
        process.fixture.event(event).await?,
        (Some(harbour.id), Some(asking))
    );
    process.fixture.cleanup().await
}

#[tokio::test]
async fn lookup_of_a_session_reopened_by_itself_is_recorded_under_it_after_another_process_ran_it()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let (harbour, garden) = (process.session().await?, process.session().await?);
    let earlier = process.request(&garden, 20_000).await?;
    process.background_task_in(&harbour, earlier).await?;
    let resumed = process.request(&harbour, 9_000).await?;
    process.background_task(resumed).await?;
    let asking = process.request(&harbour, 60).await?;

    let event = process.lookup_by(&harbour, QUERY, 40).await?;

    assert_eq!(
        process.fixture.event(event).await?,
        (Some(harbour.id), Some(asking))
    );
    process.fixture.cleanup().await
}

#[tokio::test]
async fn call_elsewhere_that_is_answered_or_older_than_the_asking_request_is_not_taken()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let (elsewhere, garden) = (process.session().await?, process.session().await?);
    let other_process = process.session().await?;
    let failed = process.request(&elsewhere, 110).await?;
    process.call(failed, QUERY).await?;
    let asking = process.request(&process.startup, 100).await?;
    let theirs = process.request(&garden, 95).await?;
    process.call(theirs, QUERY).await?;

    let their_lookup = process.lookup_by(&other_process, QUERY, 90).await?;
    let event = process.lookup(QUERY, 50).await?;
    process.pass().await?;

    assert_eq!(
        process.fixture.event(their_lookup).await?,
        (Some(garden.id), Some(theirs))
    );
    assert_eq!(
        process.fixture.event(event).await?,
        (Some(process.startup.id), Some(asking))
    );
    process.fixture.cleanup().await
}

#[tokio::test]
async fn lookup_goes_to_a_request_that_ran_for_long_and_not_to_a_newer_side_call()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let asking = process.request(&process.startup, 1_500).await?;
    process.ended_just_now(asking).await?;
    process.call(asking, QUERY).await?;
    let title = process.request(&process.startup, 30).await?;
    process.made_on_the_side(title).await?;

    let called = process.lookup(QUERY, 0).await?;
    let searched_for_it = process.lookup("which lamps", 0).await?;

    for event in [called, searched_for_it] {
        assert_eq!(
            process.fixture.event(event).await?,
            (Some(process.startup.id), Some(asking))
        );
    }
    process.fixture.cleanup().await
}

#[tokio::test]
async fn lookup_right_after_a_clear_moves_to_the_session_that_made_the_call() -> anyhow::Result<()>
{
    let process = Process::started().await?;
    let cleared = process.session().await?;
    let before = process.request(&process.startup, 300).await?;
    let asking = process.request(&cleared, 60).await?;
    process.call(asking, QUERY).await?;

    let event = process.lookup(QUERY, 55).await?;
    assert_eq!(
        process.fixture.event(event).await?,
        (Some(process.startup.id), Some(before)),
        "the call of the startup session may not be captured yet"
    );
    process
        .fixture
        .record_asked((None, process.ago(50)), QUERY, &[ANSWER])
        .await?;
    process.pass().await?;
    assert_eq!(process.pass().await?, 0, "nothing moves twice");

    assert_eq!(
        process.fixture.event(event).await?,
        (Some(cleared.id), Some(asking))
    );
    process.fixture.cleanup().await
}

#[tokio::test]
async fn lookup_that_took_another_sessions_call_is_given_back_once_its_own_lookup_arrives()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let elsewhere = process.session().await?;
    process.probe(&process.startup, 300).await?;
    let theirs = process.request(&elsewhere, 60).await?;
    process.call(theirs, QUERY).await?;
    process.turn(theirs, &format!("It is in {ANSWER}.")).await?;
    let event = process.lookup(QUERY, 50).await?;
    process.pass().await?;
    assert_eq!(process.fixture.event(event).await?.1, Some(theirs));
    assert_eq!(process.fixture.used(event).await?.0, [ANSWER]);

    process.lookup_by(&elsewhere, QUERY, 55).await?;
    process.pass().await?;

    assert_eq!(process.fixture.event(event).await?, (None, None));
    assert_eq!(process.fixture.used(event).await?.0, Vec::<String>::new());
    process.fixture.cleanup().await
}

#[tokio::test]
async fn lookup_of_a_codex_session_is_recorded_under_it_without_a_request() -> anyhow::Result<()> {
    let process = Process::started().await?;
    process.runs_in_codex(&process.startup).await?;

    let event = process.lookup(QUERY, 0).await?;
    process.pass().await?;

    assert_eq!(
        process.fixture.event(event).await?,
        (Some(process.startup.id), None)
    );
    process.fixture.cleanup().await
}
