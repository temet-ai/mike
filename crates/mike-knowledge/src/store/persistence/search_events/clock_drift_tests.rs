use super::resumed_fixture_tests::Process;

const QUERY: &str = "when does the tide turn";

#[tokio::test]
async fn lookup_stamped_by_a_clock_half_a_second_slow_goes_to_the_request_that_asked()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let asking = process.request(&process.startup, 10).await?;

    let event = process.lookup_by_a_slow_clock(QUERY, 10).await?;

    assert_eq!(
        process.fixture.event(event).await?,
        (Some(process.startup.id), Some(asking))
    );
    process.fixture.cleanup().await
}

#[tokio::test]
async fn lookup_stamped_by_a_slow_clock_goes_to_its_own_call_and_not_to_the_request_before()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    process.request(&process.startup, 60).await?;
    let asking = process.request(&process.startup, 10).await?;
    process.call(asking, QUERY).await?;

    let event = process.lookup_by_a_slow_clock(QUERY, 10).await?;

    assert_eq!(
        process.fixture.event(event).await?,
        (Some(process.startup.id), Some(asking))
    );
    process.fixture.cleanup().await
}

#[tokio::test]
async fn request_sent_a_second_after_a_lookup_does_not_take_it() -> anyhow::Result<()> {
    let process = Process::started().await?;
    let asking = process.request(&process.startup, 20).await?;
    process.call(asking, QUERY).await?;
    let next = process.request(&process.startup, 9).await?;
    process.call(next, QUERY).await?;

    let called = process.lookup(QUERY, 10).await?;
    let uncaptured = process.lookup("which lamps", 10).await?;
    process.pass().await?;

    for event in [called, uncaptured] {
        assert_eq!(
            process.fixture.event(event).await?,
            (Some(process.startup.id), Some(asking))
        );
    }
    process.fixture.cleanup().await
}

#[tokio::test]
async fn request_of_the_session_sent_three_seconds_later_is_not_the_one_that_asked()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    process.request(&process.startup, 7).await?;

    let event = process.lookup(QUERY, 10).await?;
    process.pass().await?;

    assert_eq!(process.fixture.event(event).await?, (None, None));
    process.fixture.cleanup().await
}

#[tokio::test]
async fn second_of_two_equal_calls_in_one_request_is_not_given_to_the_request_after()
-> anyhow::Result<()> {
    let process = Process::started().await?;
    let asking = process.request(&process.startup, 60).await?;
    process.call(asking, QUERY).await?;
    process.call(asking, QUERY).await?;
    let next = process.request(&process.startup, 9).await?;
    process.call(next, QUERY).await?;

    let first = process.lookup(QUERY, 12).await?;
    let second = process.lookup(QUERY, 10).await?;
    process.pass().await?;

    for event in [first, second] {
        assert_eq!(
            process.fixture.event(event).await?,
            (Some(process.startup.id), Some(asking))
        );
    }
    process.fixture.cleanup().await
}
