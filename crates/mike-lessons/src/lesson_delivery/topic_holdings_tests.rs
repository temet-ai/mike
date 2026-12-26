use std::sync::Arc;

use bytes::Bytes;
use chrono::{Duration, Utc};

use super::select::{catalog_for_prompt, known_topics};
use super::supplied::{read_topics, spawn_supply_records};
use crate::config::ProxyConfig;
use crate::extract::request::TurnOrigin;
use crate::filter::FilterConfig;
use crate::lesson_cache::SessionHoldings;
use crate::lesson_worker::LessonSnapshot;
use crate::pipeline::StageBody;
use crate::pipeline::held::{self, BindOutcome};
use crate::recall_injector::client_topics::proxy_note_entries;
use crate::recall_injector::formatter::{format_topic_catalog, memory_note_for};
use crate::reminders::session_lessons::build_session_lesson_reminder_text;
use crate::state::AppState;
use crate::state::lesson_hooks::SupplyCapture;
use crate::store::models::RequestId;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::Fixture;
use crate::store::persistence::supplied_items::{Placement, SuppliedTopic};
use mike_base::session_state::contexts::{ContextCause, ContextRow};
use mike_base::session_state::current;
use mike_features::reminders::stage_test_support::{StageCtxFixture, make_ctx};

const PROJECT: i64 = 1;
const DEPLOY: &str = "deploy — seen before: deploy the stack with the release script · lesson 1";
const TESTS: &str = "tests — seen before: run the narrow tests before the suite · lesson 2";

fn snapshot() -> LessonSnapshot {
    LessonSnapshot::from_topic_fixtures(
        PROJECT,
        vec![
            (
                "deploy the stack with the release script",
                Some("deploy"),
                true,
            ),
            ("run the narrow tests before the suite", Some("tests"), true),
        ],
    )
}

fn hook_body(text: &str) -> Bytes {
    let content = format!(
        "<system-reminder>\nUserPromptSubmit hook additional context: {text}\n</system-reminder>\nhello"
    );
    Bytes::from(
        serde_json::json!({
            "messages": [{"role": "user", "content": [{"type": "text", "text": content}]}]
        })
        .to_string(),
    )
}

fn mod_body() -> Bytes {
    hook_body(&format_topic_catalog(&["deploy".into(), "tests".into()]).unwrap_or_default())
}

fn compacted(session: &str, id: i64, began_at: chrono::DateTime<Utc>) {
    current::remember(
        session,
        ContextRow {
            id,
            began_at,
            cause: ContextCause::Compacted,
            summary_sha256: None,
        },
    );
}

fn hold_carried(snapshot: &LessonSnapshot, session: &str, body: &[u8]) {
    let names: Vec<String> = read_topics(body, &known_topics(snapshot, Some(PROJECT)), &[])
        .into_iter()
        .map(|topic| topic.topic)
        .collect();
    snapshot.relevance.holdings().hold_topics(session, &names);
}

async fn recording_state(f: &Fixture, snapshot: LessonSnapshot) -> anyhow::Result<AppState> {
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(f.handle.clone());
    state.lesson_cache.store(Arc::new(snapshot));
    Ok(state)
}

fn supply(state: &AppState, f: &Fixture, (request, body): (i64, &Bytes), placement: Placement) {
    let session = f.session.to_string();
    spawn_supply_records(
        state,
        SupplyCapture {
            request_id: RequestId::from_raw(u64::try_from(request).unwrap_or_default()),
            session_id: &session,
            original: body,
            proxy_lessons: &[],
            proxy_topics: &[],
            proxy_cards: &[],
            project_id: Some(PROJECT),
            own_lane: true,
            starts_context: placement.starts_context,
            continues: placement.continues,
        },
    );
}

async fn bind_each(session: &str, bodies: &[Bytes]) -> anyhow::Result<Vec<BindOutcome>> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let resolved = state.resolve_session_toggles(session);
    let (filter_cfg, snapshot) = (FilterConfig::default(), LessonSnapshot::default());
    let origin = TurnOrigin::Primary;
    let ctx = make_ctx(StageCtxFixture {
        state: &state,
        session_toggles: &resolved,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &snapshot,
        turn_origin: &origin,
        session_id: session,
        cwd: "proj",
        project_id: Some(PROJECT),
        is_tool_loop: false,
        subagent_persona: None,
    });
    let mut outcomes = Vec::new();
    for (index, sent) in (920_000u64..).zip(bodies) {
        let mut stage_body = StageBody::new(sent.clone(), "orig".to_string());
        let Some(pending) = held::observe(&ctx, &mut stage_body) else {
            anyhow::bail!("the main lane is observed");
        };
        outcomes.push(pending.bind(&state, RequestId::from_raw(index)));
    }
    Ok(outcomes)
}

async fn settled(state: &AppState) {
    state.tracker.close();
    state.tracker.wait().await;
}

async fn topic_rows(f: &Fixture) -> anyhow::Result<Vec<(String, String, String)>> {
    Ok(sqlx::query_as(
        "SELECT i.topic, i.route, i.item_text FROM memory.supplied_items i
           JOIN sessions.sessions s ON s.id = i.session_id
          WHERE s.session_uuid = $1 AND i.item_kind = 'topic'
          ORDER BY i.route, i.topic",
    )
    .bind(f.session)
    .fetch_all(f.handle.pool())
    .await?)
}

#[test]
fn topic_not_given_twice_in_one_context() {
    let snapshot = snapshot();
    let session = uuid::Uuid::new_v4().to_string();
    compacted(&session, 1, Utc::now() - Duration::hours(1));
    let first = catalog_for_prompt(
        &snapshot,
        &session,
        Some(PROJECT),
        "deploy the release",
        crate::lesson_cache::SessionAudience::Operator,
    );
    assert_eq!(first, [DEPLOY]);
    hold_carried(&snapshot, &session, &mod_body());
    assert!(
        catalog_for_prompt(
            &snapshot,
            &session,
            Some(PROJECT),
            "deploy the release",
            crate::lesson_cache::SessionAudience::Operator
        )
        .is_empty()
    );
}

fn two_lessons_on_one_topic() -> LessonSnapshot {
    LessonSnapshot::from_topic_fixtures(
        PROJECT,
        vec![
            ("deploy only from main", Some("deploy"), true),
            (
                "Watch the release checks before the deploy. They take a while.",
                Some("deploy"),
                true,
            ),
        ],
    )
}

#[test]
fn topic_line_for_tether_names_the_best_matching_lesson_of_the_topic() {
    let offered = catalog_for_prompt(
        &two_lessons_on_one_topic(),
        &uuid::Uuid::new_v4().to_string(),
        Some(PROJECT),
        "watch the release checks, then deploy",
        crate::lesson_cache::SessionAudience::Operator,
    );
    assert_eq!(
        offered,
        ["deploy — seen before: Watch the release checks before the deploy · lesson 2"]
    );
}

#[test]
fn topic_line_in_the_proxy_note_names_the_first_chosen_lesson_and_is_recorded_by_name() {
    let snapshot = two_lessons_on_one_topic();
    let chosen: Vec<_> = snapshot.for_project(Some(PROJECT)).iter().rev().collect();
    let note =
        build_session_lesson_reminder_text("s", &chosen, &snapshot, true).unwrap_or_default();
    let line = "Project memory topic relevant here: deploy — seen before: Watch the release checks before the deploy · lesson 2.";
    assert_eq!(note.matches("relevant here: ").count(), 1, "{note}");
    assert!(note.contains(line), "{note}");
    let known = known_topics(&snapshot, Some(PROJECT));
    let expected = |route: &'static str| SuppliedTopic {
        topic: "deploy".into(),
        route,
        text: line.into(),
    };
    assert_eq!(
        read_topics(b"{}", &known, &proxy_note_entries(&note)),
        [expected("proxy")]
    );
    assert_eq!(
        read_topics(&hook_body(line), &known, &[]),
        [expected("tether")]
    );
}

#[test]
fn topic_given_again_after_compaction() {
    let snapshot = snapshot();
    let session = uuid::Uuid::new_v4().to_string();
    compacted(&session, 1, Utc::now() - Duration::hours(1));
    hold_carried(&snapshot, &session, &mod_body());
    assert!(
        catalog_for_prompt(
            &snapshot,
            &session,
            Some(PROJECT),
            "deploy the release",
            crate::lesson_cache::SessionAudience::Operator
        )
        .is_empty()
    );
    compacted(&session, 2, Utc::now() + Duration::seconds(1));
    assert_eq!(
        catalog_for_prompt(
            &snapshot,
            &session,
            Some(PROJECT),
            "deploy the release",
            crate::lesson_cache::SessionAudience::Operator
        ),
        [DEPLOY]
    );
}

#[test]
fn proxy_topics_recorded_from_injected_list_not_replayed_bytes() {
    let snapshot = snapshot();
    let session = uuid::Uuid::new_v4().to_string();
    let lessons: Vec<_> = snapshot.for_project(Some(PROJECT)).iter().take(1).collect();
    let reminder =
        build_session_lesson_reminder_text(&session, &lessons, &snapshot, true).unwrap_or_default();
    let injected = proxy_note_entries(&reminder);
    assert_eq!(injected, [DEPLOY]);
    let replayed = memory_note_for("another-session", &["tests".into()]).unwrap_or_default();
    let body = hook_body(&replayed);
    let found = read_topics(&body, &known_topics(&snapshot, Some(PROJECT)), &injected);
    assert_eq!(
        found,
        vec![SuppliedTopic {
            topic: "deploy".into(),
            route: "proxy",
            text: format!("Project memory topic relevant here: {DEPLOY}."),
        }]
    );
}

#[tokio::test]
async fn client_note_records_topic_row_with_route() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let state = recording_state(&f, snapshot()).await?;
    let tether = hook_body(
        "Project memory topic relevant here: deploy.\nProject memory topic relevant here: tests.",
    );
    supply(
        &state,
        &f,
        (f.requests[0], &mod_body()),
        Placement::default(),
    );
    supply(&state, &f, (f.requests[1], &tether), Placement::default());
    settled(&state).await;
    let plural = "Project memory topics relevant here: deploy, tests.";
    let rows = topic_rows(&f).await?;
    let expected = [
        ("deploy", "mod", plural),
        ("tests", "mod", plural),
        (
            "deploy",
            "tether",
            "Project memory topic relevant here: deploy.",
        ),
        (
            "tests",
            "tether",
            "Project memory topic relevant here: tests.",
        ),
    ]
    .map(|(t, r, x)| (t.to_owned(), r.to_owned(), x.to_owned()));
    assert_eq!(rows, expected);
    let session = f.session.to_string();
    let snapshot = state.lesson_cache.load();
    let holdings = snapshot.relevance.holdings();
    assert!(holdings.holds_topic(&session, "deploy") && holdings.holds_topic(&session, "tests"));
    Ok(())
}

#[tokio::test]
async fn whole_resend_of_note_adds_no_topic_row() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let state = recording_state(&f, snapshot()).await?;
    let session = f.session.to_string();
    let body = mod_body();
    let outcomes = bind_each(&session, &[body.clone(), body.clone()]).await?;
    for (request, bound) in f.requests.iter().zip(&outcomes) {
        let placement = Placement {
            starts_context: bound.starts_context,
            continues: bound.continues,
        };
        supply(&state, &f, (*request, &body), placement);
        settled(&state).await;
    }
    assert_eq!(
        topic_rows(&f).await?.len(),
        2,
        "one row per topic for two whole re-sends"
    );
    Ok(())
}

#[tokio::test]
async fn client_placed_topics_suppressed_after_switch_to_proxy() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let state = recording_state(&f, snapshot()).await?;
    let session = f.session.to_string();
    supply(
        &state,
        &f,
        (f.requests[0], &mod_body()),
        Placement::default(),
    );
    settled(&state).await;
    let snapshot = state.lesson_cache.load();
    assert_topics_held(&snapshot, &session);
    let restored = SessionHoldings::default();
    restored.apply_restored(
        f._db
            .persist()
            .await?
            .load_session_state(f.session)
            .await?
            .held,
    );
    assert!(restored.holds_topic(&session, "deploy") && restored.holds_topic(&session, "tests"));
    compacted(&session, 9, Utc::now() + Duration::seconds(1));
    assert!(!restored.holds_topic(&session, "deploy"));
    let mut again = catalog_for_prompt(
        &snapshot,
        &session,
        Some(PROJECT),
        "deploy and run tests",
        crate::lesson_cache::SessionAudience::Operator,
    );
    again.sort();
    assert_eq!(again, [DEPLOY, TESTS]);
    Ok(())
}

fn assert_topics_held(snapshot: &LessonSnapshot, session: &str) {
    let holdings = snapshot.relevance.holdings();
    assert!(holdings.holds_topic(session, "deploy") && holdings.holds_topic(session, "tests"));
    assert!(
        catalog_for_prompt(
            snapshot,
            session,
            Some(PROJECT),
            "deploy and run tests",
            crate::lesson_cache::SessionAudience::Operator
        )
        .is_empty()
    );
    let lessons: Vec<_> = snapshot.for_project(Some(PROJECT)).iter().collect();
    let proxy = build_session_lesson_reminder_text(session, &lessons, snapshot, true);
    assert_eq!(
        proxy, None,
        "the proxy offers neither topic the client placed"
    );
}

#[tokio::test]
async fn topic_holdings_restored_from_supplied_items_after_fresh_handle() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let lessons = f.handle.lessons();
    let topic = |name: &str| SuppliedTopic {
        topic: name.into(),
        route: "tether",
        text: format!("Project memory topic relevant here: {name}."),
    };
    lessons
        .record_supplied_topics(
            f.requests[0],
            f.session,
            &[topic("old")],
            Placement::default(),
        )
        .await?;
    sqlx::query(
        "UPDATE memory.supplied_items SET supplied_at = now() - interval '2 hours'
          WHERE topic = 'old' AND request_id = $1",
    )
    .bind(f.requests[0])
    .execute(f.handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO state.session_contexts (session_id, began_at, cause, reported_by)
         SELECT id, now() - interval '1 hour', 'compacted', 'proxy'
           FROM sessions.sessions WHERE session_uuid = $1",
    )
    .bind(f.session)
    .execute(f.handle.pool())
    .await?;
    lessons
        .record_supplied_topics(
            f.requests[1],
            f.session,
            &[topic("deploy")],
            Placement::default(),
        )
        .await?;
    let fresh = f._db.persist().await?;
    let rows = fresh.load_session_state(f.session).await?.held.topics;
    let names: Vec<&str> = rows.iter().map(|row| row.topic.as_str()).collect();
    assert_eq!(
        names,
        ["deploy"],
        "only topics placed in the current context are restored"
    );
    let holdings = SessionHoldings::default();
    holdings.apply_topic_rows(rows);
    let session = f.session.to_string();
    assert!(holdings.holds_topic(&session, "deploy"));
    assert!(!holdings.holds_topic(&session, "old"));
    Ok(())
}
