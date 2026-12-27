use super::*;
use crate::store::persistence::test_support::{
    TEST_HOST_MACHINE, acquire_ephemeral_db, seed_machine,
};

const PROJECT_SQL: &str = "INSERT INTO projects.projects (project_path, display_name)
 VALUES ($1, $1) RETURNING project_uuid";
const FOLDER_SQL: &str =
    "INSERT INTO projects.locations (project_id, machine_uuid, root_path, origin_url, created_at)
 SELECT p.id, $2, p.project_path, $3, now() - interval '9 days'
   FROM projects.projects p WHERE p.project_uuid = $1
 RETURNING location_uuid";
const REMOTE_SQL: &str = "UPDATE projects.locations SET origin_url = $2 WHERE location_uuid = $1";
const ASKED_SQL: &str = "WITH due AS (
    INSERT INTO decisions.opportunities
           (id, point, variant, subject_key, group_key, eligibility, first_asked_at, known_until)
    VALUES (gen_random_uuid(), 'project_merge', 'project_merge_v1', $1, 'repository:app', 'eligible',
            now() - interval '1 day', now() - interval '1 day')
    RETURNING id
), item AS (
    INSERT INTO decisions.items (opportunity_id, question_key, axis, item_key, position, target_type)
    SELECT id, 'same', 'same', $1, 0, 'yes_no' FROM due
)
INSERT INTO decisions.snapshots (opportunity_id, state_hash, features)
SELECT id, 'h', '{\"same\": {\"name_with_a_suffix\": 1.0}}' FROM due";
const STANDING_SQL: &str =
    "SELECT item_key, source, target, available_at > now() - interval '1 hour'
  FROM decisions.learning_evidence WHERE point = 'project_merge' ORDER BY source, target";

type Row = (String, String, String, bool);

async fn standing(persist: &PersistHandle) -> anyhow::Result<Vec<Row>> {
    Ok(sqlx::query_as(STANDING_SQL)
        .fetch_all(persist.pool())
        .await?)
}

async fn folder_of(
    persist: &PersistHandle,
    path: &str,
    remote: Option<&str>,
) -> anyhow::Result<(Uuid, Uuid)> {
    let project: Uuid = sqlx::query_scalar(PROJECT_SQL)
        .bind(path)
        .fetch_one(persist.pool())
        .await?;
    let location: Uuid = sqlx::query_scalar(FOLDER_SQL)
        .bind(project)
        .bind(TEST_HOST_MACHINE)
        .bind(remote)
        .fetch_one(persist.pool())
        .await?;
    Ok((project, location))
}

async fn has_remote(persist: &PersistHandle, location: Uuid, remote: &str) -> anyhow::Result<()> {
    sqlx::query(REMOTE_SQL)
        .bind(location)
        .bind(remote)
        .execute(persist.pool())
        .await?;
    Ok(())
}

const WRITTEN: [(&str, Option<&str>); 11] = [
    ("git@github.com:O/App.git", Some("github.com/o/app")),
    ("https://github.com/o/app/", Some("github.com/o/app")),
    (
        "ssh://git@host.net:2222/o/app.git",
        Some("host.net:2222/o/app"),
    ),
    (
        "https://token@github.com/o/app.git",
        Some("github.com/o/app"),
    ),
    (
        "https://me:pass@word@github.com/o/app",
        Some("github.com/o/app"),
    ),
    (
        "https://github.com/o/app?private_token=x#y",
        Some("github.com/o/app"),
    ),
    ("https://me:pa/ss@github.com/o/app", None),
    ("https://host.net/glpat-abc/app", None),
    ("https://host.net/o/a%20b", None),
    ("/srv/git/app.git", None),
    ("  ", None),
];

async fn no_way_to_write_a_remote_keeps_a_secret(persist: &PersistHandle) -> anyhow::Result<()> {
    let urls: Vec<&str> = WRITTEN.iter().map(|(url, _)| *url).collect();
    let keys: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT projects.remote_key(g.url) FROM unnest($1::text[]) WITH ORDINALITY AS g(url, nth)
          ORDER BY g.nth",
    )
    .bind(urls)
    .fetch_all(persist.pool())
    .await?;
    let keys: Vec<Option<&str>> = keys.iter().map(Option::as_deref).collect();
    assert_eq!(keys, WRITTEN.map(|(_, key)| key));
    Ok(())
}

#[tokio::test]
async fn a_remote_found_later_settles_an_asked_pair_and_a_removed_folder_takes_it_back()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    no_way_to_write_a_remote_keeps_a_secret(&persist).await?;
    seed_machine(persist.pool(), TEST_HOST_MACHINE).await?;
    let app_remote = "git@github.com:o/app.git";
    let (app, app_folder) = folder_of(&persist, "/pairs/app", Some(app_remote)).await?;
    let (copy, copy_folder) = folder_of(&persist, "/pairs/app-copy", None).await?;
    let pair = rules::pair_key(app, copy);
    sqlx::query(ASKED_SQL)
        .bind(&pair)
        .execute(persist.pool())
        .await?;
    sync(&persist).await?;
    assert_eq!(standing(&persist).await?, [], "one remote is still missing");

    has_remote(
        &persist,
        copy_folder,
        "https://someone:s3cret@github.com/o/app.git?token=t0ken",
    )
    .await?;
    let kept: Vec<String> =
        sqlx::query_scalar("SELECT remote FROM projects.location_origins WHERE location_uuid = $1")
            .bind(copy_folder)
            .fetch_all(persist.pool())
            .await?;
    assert_eq!(kept, ["github.com/o/app"]);
    let (tools, _) = folder_of(
        &persist,
        "/pairs/app/tools",
        Some("git@github.com:o/tools.git"),
    )
    .await?;
    sync(&persist).await?;
    let row = |key: &str, source: &str, target: &str| {
        (key.to_owned(), source.to_owned(), target.to_owned(), true)
    };
    let expected = [
        row(&pair, REMOTE_FOUND, "true"),
        row(&rules::pair_key(app, tools), REMOTE_HIDDEN, "false"),
    ];
    assert_eq!(standing(&persist).await?, expected);
    assert_eq!(sync(&persist).await?.written(), 0);

    has_remote(&persist, app_folder, "git@github.com:o/renamed.git").await?;
    let renamed = sync(&persist).await?;
    assert_eq!(renamed.written(), 0, "{renamed:?}");
    assert_eq!(standing(&persist).await?, expected);

    sqlx::query("DELETE FROM projects.locations WHERE location_uuid = $1")
        .bind(copy_folder)
        .execute(persist.pool())
        .await?;
    assert_eq!(sync(&persist).await?.withdrawn, 1);
    persist.pool().close().await;
    db.cleanup().await
}
