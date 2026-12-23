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

#[tokio::test]
async fn threads_go_along_when_all_their_sessions_get_a_project_of_their_own() -> anyhow::Result<()>
{
    let fx = Fixture::new().await?;
    let above = fx.project("tf-above").await?;
    let own = fx.project("tf-own").await?;
    let beside = fx.project("tf-beside").await?;
    let folder = fx.location(above, &fx.root("tf")).await?;
    let at = |cwd: &str| fx.root(cwd);
    let (moves, stays) = (
        fx.located(&at("tf/own/x"), above, folder, "location")
            .await?,
        fx.located(&at("tf"), above, folder, "location").await?,
    );
    let left_behind = thread(&fx, above, "plan", &[moves]).await?;
    let shared = thread(&fx, above, "shared", &[moves, stays]).await?;
    let on_purpose = thread(&fx, beside, "for-them", &[moves]).await?;
    let same_name = thread(&fx, above, "taken", &[moves]).await?;
    let had_the_name = thread(&fx, own, "taken", &[]).await?;

    becomes_a_project(&fx, own, "tf/own").await?;

    assert_eq!(filed(&fx, left_behind).await?, (own, "plan".to_owned()));
    assert_eq!(filed(&fx, shared).await?, (above, "shared".to_owned()));
    assert_eq!(
        filed(&fx, on_purpose).await?,
        (beside, "for-them".to_owned())
    );
    assert_eq!(
        filed(&fx, same_name).await?,
        (own, format!("taken-moved-{same_name}"))
    );
    assert_eq!(filed(&fx, had_the_name).await?, (own, "taken".to_owned()));
    Ok(())
}

async fn follow(fx: &Fixture) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar("SELECT work.threads_follow_sessions()")
        .fetch_one(fx.handle.pool())
        .await?)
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
async fn threads_left_behind_earlier_go_where_their_last_session_works() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (above, _) = works_in(&fx, "te").await?;
    let (between, _) = works_in(&fx, "te/mid").await?;
    let (_, earlier) = works_in(&fx, "te/first").await?;
    let (own, last) = works_in(&fx, "te/mid/own").await?;
    let both = thread(&fx, above, "both", &[earlier, last]).await?;
    let twins = [
        thread(&fx, above, "twin", &[last]).await?,
        thread(&fx, between, "twin", &[last]).await?,
    ];
    let watched = thread(&fx, above, "watched", &[last]).await?;
    sqlx::query(
        "INSERT INTO launch.conditions (machine_uuid, project_id, thread_slug, kind, action, brief)
         VALUES ($1, $2, 'watched', 'time', 'message', 'go on with it')",
    )
    .bind(fx.machine)
    .bind(above)
    .execute(fx.handle.pool())
    .await?;

    let moved = follow(&fx).await?;
    let again = follow(&fx).await?;

    assert_eq!((moved, again), (3, 0));
    assert_eq!(filed(&fx, both).await?, (own, "both".to_owned()));
    assert_eq!(filed(&fx, twins[0]).await?, (own, "twin".to_owned()));
    assert_eq!(
        filed(&fx, twins[1]).await?,
        (own, format!("twin-moved-{}", twins[1]))
    );
    assert_eq!(filed(&fx, watched).await?, (above, "watched".to_owned()));
    Ok(())
}
