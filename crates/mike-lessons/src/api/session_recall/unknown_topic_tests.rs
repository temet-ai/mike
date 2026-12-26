use axum::Json;
use axum::extract::{Path, State};
use bytes::Bytes;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{RecallRequest, post_session_recall};
use crate::config::ProxyConfig;
use crate::extract::request::TurnOrigin;
use crate::feature_toggles::ResolvedToggles;
use crate::filter::FilterConfig;
use crate::lesson_worker::refresh_lesson_cache;
use crate::pipeline::{RequestStage, StageBody, StageContext};
use crate::recall_injector::recall_topics;
use crate::recall_injector::stage::RecallInjectorStage;
use crate::reminders::supply_floor::rows_tests::shared_db;
use crate::state::AppState;
use crate::store::models::RequestId;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons::NewLessonWrite;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::test_support::{TestDbHandle, seed_project};

const DEPLOY_RULE: &str = "tag the release before the deploy";
const DESIGN_RULE: &str = "use the tokens of the design guide";
const ARCHIVED_RULE: &str = "the old rule for screens";
const UI_DESIGN_LINE: &str = "Nothing is stored for the topic \"ui-design\". The nearest topics that have lessons: \"interface-design\".";
const RECAP: &str = "The user stepped away and is coming back. Recap in under 40 words";

struct Fixture {
    db: TestDbHandle,
    persist: PersistHandle,
    state: AppState,
    project: i64,
}

async fn lesson(
    persist: &PersistHandle,
    project: i64,
    topic: &str,
    text: &str,
) -> anyhow::Result<i64> {
    let row = persist
        .lessons()
        .create_lesson_with_topic(NewLessonWrite {
            project_id: project,
            kind: "convention",
            text,
            topic: Some(topic),
            source_turn_id: None,
            agent_id: None,
            session_db_id: None,
            request_id: None,
        })
        .await?;
    Ok(row.id)
}

struct Delivered {
    text: Option<String>,
    stage: Value,
}

impl Fixture {
    async fn boot() -> anyhow::Result<Self> {
        let db = shared_db().await?;
        let persist = db.persist().await?;
        let path = format!("/srv/unknown-topic-{}", Uuid::new_v4());
        let project = seed_project(persist.pool(), &path).await?;
        lesson(&persist, project, "deploy-safety", DEPLOY_RULE).await?;
        lesson(&persist, project, "interface-design", DESIGN_RULE).await?;
        let archived = lesson(&persist, project, "ui-design", ARCHIVED_RULE).await?;
        persist
            .lessons()
            .archive_lesson(archived, "expired", None)
            .await?;
        let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
        crate::state::serve_every_stage_for_tests(&state);
        state.persist = Some(persist.clone());
        refresh_lesson_cache(&state).await;
        Ok(Self {
            db,
            persist,
            state,
            project,
        })
    }

    async fn by_client(&self, session: Uuid, topics: &[&str]) -> anyhow::Result<Option<String>> {
        self.state
            .session_places
            .set(session.to_string(), self.project);
        let request = Json(RecallRequest {
            project: "/srv/unknown-topic".to_owned(),
            topics: topics.iter().map(|topic| (*topic).to_owned()).collect(),
        });
        let Json(answer) = post_session_recall(
            State(self.state.clone()),
            Path(session.to_string()),
            request,
        )
        .await
        .map_err(|status| anyhow::anyhow!("the recall route answered {status}"))?;
        Ok(answer.text)
    }

    async fn by_proxy(
        &self,
        session: Uuid,
        topics: &[&str],
        prompt: &str,
    ) -> anyhow::Result<Delivered> {
        let session = session.to_string();
        let mut toggles: ResolvedToggles = (*self.state.resolve_session_toggles(&session)).clone();
        toggles.recall_injector = true;
        let tags: String = topics
            .iter()
            .map(|topic| format!("<mem:recall topic=\"{topic}\"/>"))
            .collect();
        let raw = serde_json::to_vec(&json!({"messages": [
            {"role": "user", "content": "start"},
            {"role": "assistant", "content": tags},
            {"role": "user", "content": [{"type": "text", "text": prompt}]}
        ]}))?;
        let mut body = StageBody::new(Bytes::from(raw), "orig".to_owned());
        let context = StageContext {
            state: &self.state,
            session_toggles: &toggles,
            filter_cfg: &FilterConfig::default(),
            lesson_snapshot: &self.state.lesson_cache.load_full(),
            session_id: &session,
            cwd: "",
            project_id: Some(self.project),
            turn_origin: &TurnOrigin::Primary,
            request_id: RequestId::next(),
            is_tool_loop: false,
            subagent_persona: None,
            has_agent_id: false,
        };
        RecallInjectorStage.apply(&context, &mut body).await;
        let sent: Value = serde_json::from_slice(body.body())?;
        let manifest = body.into_parts().manifest.finish("orig".to_owned());
        Ok(Delivered {
            text: sent["messages"][2]["content"][1]["text"]
                .as_str()
                .map(str::to_owned),
            stage: serde_json::to_value(&manifest.stages[0])?,
        })
    }

    async fn close(self) -> anyhow::Result<()> {
        self.state.shutdown().cancel();
        self.persist.pool().close().await;
        self.db.cleanup().await
    }
}

fn block(body: &str) -> String {
    format!("<system-reminder source=\"proxy-recall\">\n{body}\n</system-reminder>")
}

fn with_the_deploy_lesson(line: &str) -> String {
    let lessons = block(&format!(
        "Recalled project memory:\n\n[topic: deploy-safety]\n(convention) {DEPLOY_RULE}"
    ));
    format!("{}\n{lessons}", block(line))
}

#[tokio::test]
async fn unknown_topic_by_the_client_route_is_told_once_with_the_nearest_live_topic()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let session = Uuid::new_v4();
    let first = f.by_client(session, &["ui-design"]).await?;
    assert_eq!(first, Some(block(UI_DESIGN_LINE)));
    assert_eq!(f.by_client(session, &["ui-design"]).await?, None);
    let other = f.by_client(Uuid::new_v4(), &["ui-design"]).await?;
    assert_eq!(other, Some(block(UI_DESIGN_LINE)));
    f.close().await
}

#[tokio::test]
async fn unknown_topic_by_the_proxy_is_told_once_with_the_nearest_live_topic() -> anyhow::Result<()>
{
    let f = Fixture::boot().await?;
    let session = Uuid::new_v4();
    let first = f.by_proxy(session, &["ui-design"], "go on").await?;
    assert_eq!(first.text, Some(block(UI_DESIGN_LINE)));
    assert_eq!(first.stage["reason_code"], "recall_unknown_topic_told");
    assert_eq!(
        first.stage["resolved_parameters"],
        json!({"topics": [], "unknown_topics": ["ui-design"], "lesson_count": 0})
    );
    let again = f.by_proxy(session, &["ui-design"], "and now").await?;
    assert_eq!(again.text, None);
    assert_eq!(again.stage["reason_code"], "recall_no_lessons");
    f.close().await
}

#[tokio::test]
async fn known_and_unknown_topic_together_bring_the_lessons_and_the_line() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let topics = ["deploy-safety", "ui-design"];
    let expected = Some(with_the_deploy_lesson(UI_DESIGN_LINE));
    assert_eq!(f.by_client(Uuid::new_v4(), &topics).await?, expected);
    let by_proxy = f.by_proxy(Uuid::new_v4(), &topics, "go on").await?;
    assert_eq!(by_proxy.text, expected);
    assert_eq!(by_proxy.stage["reason_code"], "recall_lessons_injected");
    assert_eq!(
        by_proxy.stage["resolved_parameters"]["topics"],
        json!(["deploy-safety"])
    );
    f.close().await
}

#[tokio::test]
async fn known_and_unknown_topic_asked_again_bring_nothing_a_second_time() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let session = Uuid::new_v4();
    let topics = ["deploy-safety", "ui-design"];
    assert!(f.by_proxy(session, &topics, "go on").await?.text.is_some());
    assert_eq!(f.by_proxy(session, &topics, "and now").await?.text, None);
    f.close().await
}

#[tokio::test]
async fn unknown_topic_beside_lessons_the_session_holds_brings_only_the_line() -> anyhow::Result<()>
{
    let f = Fixture::boot().await?;
    let session = Uuid::new_v4();
    let lessons = f.by_proxy(session, &["deploy-safety"], "go on").await?;
    assert!(lessons.text.unwrap_or_default().contains(DEPLOY_RULE));
    let line = f
        .by_proxy(session, &["deploy-safety", "ui-design"], "and now")
        .await?;
    assert_eq!(line.text, Some(block(UI_DESIGN_LINE)));
    assert_eq!(line.stage["resolved_parameters"]["topics"], json!([]));
    f.close().await
}

#[tokio::test]
async fn archived_topic_is_not_named_as_a_near_one() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let text = f.by_client(Uuid::new_v4(), &["design-ui"]).await?;
    assert_eq!(
        text,
        Some(block(&UI_DESIGN_LINE.replace("ui-design", "design-ui")))
    );
    f.close().await
}

#[tokio::test]
async fn topic_the_decision_model_mapped_brings_its_lessons_without_a_line() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    recall_topics::remember(&f.persist, f.project, "releasing", "deploy-safety");
    let text = f
        .by_client(Uuid::new_v4(), &["releasing"])
        .await?
        .unwrap_or_default();
    assert!(text.contains(DEPLOY_RULE), "{text}");
    assert!(!text.contains("Nothing is stored"), "{text}");
    f.close().await
}

#[tokio::test]
async fn unknown_topic_before_an_away_recap_waits_for_the_session_s_own_turn() -> anyhow::Result<()>
{
    let f = Fixture::boot().await?;
    let session = Uuid::new_v4();
    let recap = f.by_proxy(session, &["ui-design"], RECAP).await?;
    assert_eq!(recap.text, None);
    let own = f.by_proxy(session, &["ui-design"], "go on").await?;
    assert_eq!(own.text, Some(block(UI_DESIGN_LINE)));
    f.close().await
}
