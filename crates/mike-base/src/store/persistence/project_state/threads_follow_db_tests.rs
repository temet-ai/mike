use uuid::Uuid;

use super::fixture::Fixture;
use super::write::AddedLocation;

async fn thread(fx: &Fixture, project: i64, slug: &str, by: &[Uuid]) -> anyhow::Result<i64> {
    let id = sqlx::query_scalar(
        "INSERT INTO work.threads (project_id, slug, title, status)
         VALUES ($1, $2, $2, 'active') RETURNING id",
    )
    .bind(project)
    .bind(slug)
    .fetch_one(fx.handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO work.thread_sessions (thread_id, session_uuid, contribution, last_seen_at)
         SELECT $1, wrote.session, '', now() + wrote.nth * interval '1 minute'
           FROM unnest($2::uuid[]) WITH ORDINALITY AS wrote(session, nth)",
    )
    .bind(id)
    .bind(by)
    .execute(fx.handle.pool())
    .await?;
    Ok(id)
}

async fn filed(fx: &Fixture, thread: i64) -> anyhow::Result<(i64, String)> {
    Ok(
        sqlx::query_as("SELECT project_id, slug FROM work.threads WHERE id = $1")
            .bind(thread)
            .fetch_one(fx.handle.pool())
            .await?,
    )
}

async fn becomes_a_project(fx: &Fixture, project: i64, folder: &str) -> anyhow::Result<()> {
    match fx
        .handle
        .add_location(project, fx.machine, &fx.root(folder))
        .await?
    {
        AddedLocation::Added(_) => Ok(()),
        other => anyhow::bail!("location not added: {other:?}"),
    }
}

async fn follow(fx: &Fixture) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT work.threads_follow_sessions(true)")
            .fetch_one(fx.handle.pool())
            .await?,
    )
}

async fn works_in(fx: &Fixture, folder: &str) -> anyhow::Result<(i64, Uuid)> {
    let project = fx.project(folder).await?;
    let location = fx.location(project, &fx.root(folder)).await?;
    let session = fx
        .located(&fx.root(folder), project, location, "location")
        .await?;
    Ok((project, session))
}

#[tokio::test]
async fn threads_go_along_when_all_their_sessions_get_a_project_of_their_own() -> anyhow::Result<()>
{
    let fx = Fixture::new().await?;
    let above = fx.project("tf-above").await?;
    let own = fx.project("tf-own").await?;
    let folder = fx.location(above, &fx.root("tf")).await?;
    let (beside, _) = works_in(&fx, "tf-beside").await?;
    let (moves, stays) = (
        fx.located(&fx.root("tf/own/x"), above, folder, "location")
            .await?,
        fx.located(&fx.root("tf"), above, folder, "location")
            .await?,
    );
    let left_behind = thread(&fx, above, "plan", &[moves]).await?;
    let shared = thread(&fx, above, "shared", &[moves, stays]).await?;
    let for_beside = thread(&fx, beside, "for-them", &[moves]).await?;
    let same_name = thread(&fx, above, "taken", &[moves]).await?;
    let had_the_name = thread(&fx, own, "taken", &[]).await?;

    becomes_a_project(&fx, own, "tf/own").await?;
    let for_above = thread(&fx, above, "for-all", &[moves]).await?;
    let unrelated = fx.project("tf-unrelated").await?;
    becomes_a_project(&fx, unrelated, "tf/unrelated").await?;

    assert_eq!(filed(&fx, left_behind).await?, (own, "plan".to_owned()));
    assert_eq!(filed(&fx, shared).await?, (above, "shared".to_owned()));
    assert_eq!(
        filed(&fx, for_beside).await?,
        (beside, "for-them".to_owned())
    );
    assert_eq!(filed(&fx, for_above).await?, (above, "for-all".to_owned()));
    assert_eq!(
        filed(&fx, same_name).await?,
        (own, format!("taken-moved-{same_name}"))
    );
    assert_eq!(filed(&fx, had_the_name).await?, (own, "taken".to_owned()));
    Ok(())
}

#[tokio::test]
async fn threads_catch_up_when_the_pass_that_moved_their_sessions_broke_off() -> anyhow::Result<()>
{
    let fx = Fixture::new().await?;
    let (above, _) = works_in(&fx, "tb").await?;
    let missed = thread(&fx, above, "missed", &[]).await?;
    let (own, session) = works_in(&fx, "tb/own").await?;
    sqlx::query(
        "INSERT INTO work.thread_sessions (thread_id, session_uuid, contribution) VALUES ($1, $2, '')",
    )
    .bind(missed)
    .bind(session)
    .execute(fx.handle.pool())
    .await?;
    sqlx::query("UPDATE projects.locations SET replacement_done_at = NULL WHERE project_id = $1")
        .bind(own)
        .execute(fx.handle.pool())
        .await?;

    assert_eq!(fx.handle.resume_pending_replacements().await?, 1);

    assert_eq!(filed(&fx, missed).await?, (own, "missed".to_owned()));
    Ok(())
}

#[tokio::test]
async fn threads_misfiled_earlier_go_where_their_last_session_below_works() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (above, _) = works_in(&fx, "te").await?;
    let (between, _) = works_in(&fx, "te/mid").await?;
    let (_, earlier) = works_in(&fx, "te/first").await?;
    let (own, last) = works_in(&fx, "te/mid/own").await?;
    let (_, far) = works_in(&fx, "te-far").await?;
    let (_, farther) = works_in(&fx, "te-farther").await?;
    let lost_its_folder = fx.project("te-again").await?;
    let now = fx.project("te-now").await?;
    let again = fx.location(now, &fx.root("te-again")).await?;
    let there = fx
        .located(&fx.root("te-again"), now, again, "location")
        .await?;
    let both = thread(&fx, above, "both", &[earlier, last]).await?;
    let half = thread(&fx, above, "half", &[last, far]).await?;
    let mostly_far = thread(&fx, above, "mostly-far", &[last, far, farther]).await?;
    let twins = [
        thread(&fx, above, "twin", &[last]).await?,
        thread(&fx, between, "twin", &[last]).await?,
    ];
    let same_folder = thread(&fx, lost_its_folder, "same-folder", &[there]).await?;
    let watched = thread(&fx, above, "watched", &[last]).await?;
    sqlx::query(
        "INSERT INTO launch.conditions (machine_uuid, project_id, thread_slug, kind, action, brief)
         VALUES ($1, $2, 'watched', 'time', 'message', 'go on with it')",
    )
    .bind(fx.machine)
    .bind(above)
    .execute(fx.handle.pool())
    .await?;

    assert_eq!((follow(&fx).await?, follow(&fx).await?), (5, 0));

    assert_eq!(filed(&fx, both).await?, (own, "both".to_owned()));
    assert_eq!(filed(&fx, half).await?, (own, "half".to_owned()));
    assert_eq!(
        filed(&fx, mostly_far).await?,
        (above, "mostly-far".to_owned())
    );
    assert_eq!(filed(&fx, twins[0]).await?, (own, "twin".to_owned()));
    assert_eq!(
        filed(&fx, twins[1]).await?,
        (own, format!("twin-moved-{}", twins[1]))
    );
    assert_eq!(
        filed(&fx, same_folder).await?,
        (now, "same-folder".to_owned())
    );
    assert_eq!(filed(&fx, watched).await?, (above, "watched".to_owned()));
    Ok(())
}
