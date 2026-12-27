use super::*;
use crate::llm::decisions::learning::origin_there;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};
use crate::store::persistence::work_threads::{
    CheckpointInput, EntryInput, MetaUpdate, StateFields,
};

fn kept(ended_as: Option<&str>, hours: i64) -> KeptState {
    let at = DateTime::UNIX_EPOCH;
    KeptState {
        thread: ThreadIdentity {
            id: 4,
            slug: "a-thread".to_owned(),
            title: Some("A thread".to_owned()),
            goal: None,
            status: Some("done".to_owned()),
            branch: None,
            worktree: None,
            last_session_uuid: None,
            source_path: None,
            parse_error: None,
            created_at: at,
            updated_at: at,
        },
        kept: sqlx::types::Json(Kept {
            tldr: "Shipped.".to_owned(),
            where_we_are: "Shipped.".to_owned(),
            next_up: String::new(),
            blockers: String::new(),
            open_questions: String::new(),
            updated_at: at,
        }),
        ended_as: ended_as.map(str::to_owned),
        ended_later: false,
        known_at: at + Duration::hours(hours),
        event: "thread_log:9".to_owned(),
        origins: sqlx::types::Json(vec![origin_there("thread_log", 9)]),
        answered: sqlx::types::Json(BTreeMap::new()),
    }
}

fn closed_later(ended_as: &str, hours: i64) -> KeptState {
    KeptState {
        ended_later: true,
        ..kept(Some(ended_as), hours)
    }
}

#[test]
fn a_status_set_with_the_state_settles_both_questions() {
    let done = targets(&kept(Some("done"), 0), false);
    assert_eq!(done, [(FINISHED, true), (PARKED, false)]);
    let parked = targets(&kept(Some("parked"), 0), true);
    assert_eq!(parked, [(FINISHED, false), (PARKED, true)]);
}

#[test]
fn work_that_went_on_later_than_a_day_leaves_open_whether_it_was_parked() {
    let soon = targets(&kept(None, 2), true);
    assert_eq!(soon, [(FINISHED, false), (PARKED, false)]);
    assert_eq!(targets(&kept(None, 48), true), [(FINISHED, false)]);
}

#[test]
fn an_example_does_not_show_the_status_it_is_about() {
    let examples = examples_of(&kept(Some("done"), 0));
    let axes: Vec<&str> = examples.iter().map(|one| one.axis.as_str()).collect();
    assert_eq!(axes, [FINISHED], "nothing says that it is parked");
    let ask = examples[0].ask.clone().unwrap_or_default();
    assert_eq!(ask[THIS_QUESTION], FINISHED);
    assert_eq!(ask["state"]["_learning"][FINISHED], examples[0].features);
    assert_eq!(ask["state"]["current_status"], Value::Null);
    assert_eq!(examples[0].features["no_next_step"], 1.0);
    assert_eq!(examples[0].group_key, "thread:4");
}

#[test]
fn a_status_that_followed_within_a_day_settles_the_state_it_was_given_for() {
    let done = targets(&closed_later("done", 3), false);
    assert_eq!(done, [(FINISHED, true), (PARKED, false)]);
    let parked = targets(&closed_later("parked", 3), true);
    assert_eq!(parked, [(FINISHED, false), (PARKED, true)]);
    assert_eq!(targets(&closed_later("done", 48), false), []);
    assert_eq!(targets(&closed_later("parked", 48), true), []);
}

#[test]
fn a_thread_closed_later_with_work_still_listed_leaves_that_state_open() {
    assert_eq!(targets(&closed_later("done", 3), true), []);
    let mut state = closed_later("done", 3);
    assert_eq!(examples_of(&state)[0].source, STATUS_SET_LATER);
    state.kept.0.next_up = "Merge it".to_owned();
    assert!(examples_of(&state).is_empty());
}

#[test]
fn an_example_carries_what_mike_did_about_the_same_state() {
    let mut state = kept(None, 2);
    state.kept.0.tldr = "Parked until Monday.".to_owned();
    state.answered.0 = BTreeMap::from([(PARKED.to_owned(), "true".to_owned())]);
    let found: Vec<(String, String, Option<String>)> = examples_of(&state)
        .into_iter()
        .map(|one| (one.axis, one.target, one.incumbent))
        .collect();
    let row = |axis: &str, did: Option<&str>| {
        (axis.to_owned(), "false".to_owned(), did.map(str::to_owned))
    };
    assert_eq!(found, [row(FINISHED, None), row(PARKED, Some("true"))]);
}

async fn checkpoint(
    persist: &PersistHandle,
    project: i64,
    (tldr, next_up): (&str, &str),
    status: &str,
) -> anyhow::Result<()> {
    checkpoint_of("a-thread", persist, project, (tldr, next_up), status).await
}

async fn checkpoint_of(
    slug: &str,
    persist: &PersistHandle,
    project: i64,
    (tldr, next_up): (&str, &str),
    status: &str,
) -> anyhow::Result<()> {
    let files: Vec<String> = Vec::new();
    let input = CheckpointInput {
        slug,
        tldr,
        state: StateFields {
            where_we_are: tldr,
            next_up,
            blockers: "",
            open_questions: "",
            decisions: "",
            files: &files,
        },
        session_uuid: None,
        commit_sha: None,
        contribution: None,
        meta: MetaUpdate {
            title: Some("A thread"),
            status: Some(status),
            ..MetaUpdate::default()
        },
    };
    persist
        .launch()
        .checkpoint_work_thread(project, &input)
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    Ok(())
}

#[tokio::test]
async fn sync_reads_what_the_thread_became_and_a_second_run_adds_nothing() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), "/src/evidence").await?;
    checkpoint(&persist, project, ("Started.", "Build it"), "active").await?;
    checkpoint(&persist, project, ("Built.", "Merge it"), "active").await?;
    checkpoint(&persist, project, ("Merged and deployed.", ""), "done").await?;
    let first = sync(&persist).await?;
    assert_eq!((first.added, first.revised), (2, 0), "{first:?}");
    let again = sync(&persist).await?;
    assert_eq!((again.written(), again.unchanged), (0, 2), "{again:?}");
    let finished: Vec<(String, String)> = sqlx::query_as(
        "SELECT source, target FROM decisions.learning_examples
          WHERE point = $1 AND axis = $2 ORDER BY decided_at",
    )
    .bind(POINT)
    .bind(FINISHED)
    .fetch_all(persist.pool())
    .await?;
    let expected = [(WORK_CONTINUED, "false"), (STATUS_WITH_STATE, "true")];
    let expected = expected.map(|(source, target)| (source.to_owned(), target.to_owned()));
    assert_eq!(finished, expected);
    persist.pool().close().await;
    db.cleanup().await
}

async fn suggested(persist: &PersistHandle, project: i64, slug: &str) -> anyhow::Result<()> {
    let data = json!({ "point": POINT, "suggested_status": PARKED_STATUS });
    let entry = EntryInput {
        slug,
        kind: "finding",
        body: "looks parked",
        summary: Some("The decision model suggests status `parked`"),
        session_uuid: None,
        commit_sha: None,
        data: Some(&data),
    };
    persist
        .launch()
        .add_work_thread_entry(project, &entry)
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    Ok(())
}

async fn set_status(
    persist: &PersistHandle,
    project: i64,
    slug: &str,
    status: &str,
) -> anyhow::Result<()> {
    let meta = MetaUpdate {
        status: Some(status),
        ..MetaUpdate::default()
    };
    persist
        .launch()
        .update_work_thread_meta(project, slug, &meta)
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    Ok(())
}

async fn the_state_is_an_hour_old(
    persist: &PersistHandle,
    project: i64,
    slug: &str,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE work.thread_state s SET updated_at = s.updated_at - interval '1 hour'
           FROM work.threads t
          WHERE t.id = s.thread_id AND t.project_id = $1 AND t.slug = $2",
    )
    .bind(project)
    .bind(slug)
    .execute(persist.pool())
    .await?;
    Ok(())
}

async fn standing(
    persist: &PersistHandle,
    project: i64,
    slug: &str,
) -> anyhow::Result<Vec<(String, String, String)>> {
    Ok(sqlx::query_as(
        "SELECT e.source, e.axis, e.target
           FROM decisions.learning_evidence e
           JOIN work.threads t ON e.group_key = 'thread:' || t.id
          WHERE e.point = $1 AND t.project_id = $2 AND t.slug = $3
          ORDER BY e.decided_at, e.axis",
    )
    .bind(POINT)
    .bind(project)
    .bind(slug)
    .fetch_all(persist.pool())
    .await?)
}

type Expected = (String, String, String);

fn row(source: &str, axis: &str, target: bool) -> Expected {
    (source.to_owned(), axis.to_owned(), target.to_string())
}

async fn after_a_pass(
    persist: &PersistHandle,
    project: i64,
    expected: &[(&str, &[Expected])],
) -> anyhow::Result<Synced> {
    let synced = sync(persist).await?;
    for (slug, rows) in expected {
        assert_eq!(&standing(persist, project, slug).await?, rows, "{slug}");
    }
    Ok(synced)
}

async fn a_suggestion_ignored_and_one_followed(
    persist: &PersistHandle,
    project: i64,
) -> anyhow::Result<()> {
    let waits = ("Parked until the review.", "Wait for the review");
    for slug in ["ignored", "followed"] {
        checkpoint_of(slug, persist, project, waits, "active").await?;
        the_state_is_an_hour_old(persist, project, slug).await?;
        suggested(persist, project, slug).await?;
    }
    let going_on = ("Going on.", "Build it");
    checkpoint_of("ignored", persist, project, going_on, "active").await?;
    set_status(persist, project, "followed", PARKED_STATUS).await?;
    let went_on = [FINISHED, PARKED].map(|axis| row(WORK_CONTINUED, axis, false));
    after_a_pass(
        persist,
        project,
        &[("ignored", &went_on), ("followed", &[])],
    )
    .await?;
    Ok(())
}

async fn a_thread_closed_later_and_opened_again(
    persist: &PersistHandle,
    project: i64,
) -> anyhow::Result<()> {
    let shipped = ("Merged and deployed.", "");
    checkpoint_of("closed", persist, project, shipped, "active").await?;
    the_state_is_an_hour_old(persist, project, "closed").await?;
    after_a_pass(persist, project, &[("closed", &[])]).await?;

    set_status(persist, project, "closed", DONE).await?;
    let closed = [row(STATUS_SET_LATER, FINISHED, true)];
    after_a_pass(persist, project, &[("closed", &closed)]).await?;
    let again = after_a_pass(persist, project, &[("closed", &closed)]).await?;
    assert_eq!(again.written(), 0, "{again:?}");

    let new_work = ("New work came up.", "Build it");
    checkpoint_of("closed", persist, project, new_work, "active").await?;
    let reopened = after_a_pass(persist, project, &[("closed", &[])]).await?;
    assert_eq!(reopened.withdrawn, 1, "{reopened:?}");
    Ok(())
}

#[tokio::test]
async fn later_events_teach_about_open_states_and_are_taken_back() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), "/src/later").await?;
    a_suggestion_ignored_and_one_followed(&persist, project).await?;
    a_thread_closed_later_and_opened_again(&persist, project).await?;
    persist.pool().close().await;
    db.cleanup().await
}
