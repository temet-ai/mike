use std::collections::HashSet;
use std::sync::Arc;

use super::*;
use crate::extract::request::TurnOrigin;
use crate::lesson_cache::{LessonAudience, SessionAudience};
use crate::lesson_worker::{InjectableLesson, LessonRoute, LessonSnapshot};
use crate::reminders::session_lessons::{SessionLessonsRequest, apply_session_lessons_counted};
use crate::reminders::test_support::noop_push_deps;
use crate::reminders::{RemindersConfig, RemindersOutcome};
use crate::store::models::RequestId;

const PROJECT: i64 = 1;
const SHARED_ID: i64 = 90;
const SHARED_TEXT: &str = "merge without waiting for the release build";
const PROMPT: &str = "merge the release build and run the migration";

fn with_covered_shared_lesson(own: Vec<(&str, Option<&str>, bool)>) -> LessonSnapshot {
    let mut snapshot = LessonSnapshot::from_topic_fixtures(PROJECT, own);
    snapshot.shared = vec![InjectableLesson {
        id: SHARED_ID,
        kind: "convention".to_owned(),
        text: SHARED_TEXT.to_owned(),
        topic: None,
        agent_id: None,
        revision: 1,
        route: LessonRoute::Injection,
        source_session: None,
        audience: Some(LessonAudience::Any),
        situational: false,
    }];
    let withheld: HashSet<i64> = snapshot
        .topic_withheld
        .iter()
        .copied()
        .chain([SHARED_ID])
        .collect();
    snapshot.topic_withheld = Arc::new(withheld);
    snapshot.shared_covered = Arc::new(HashSet::from([SHARED_ID]));
    snapshot
}

fn ask(snapshot: &LessonSnapshot, content_only: bool) -> PromptLessons<'_> {
    PromptLessons {
        snapshot,
        session_id: "shared-withheld",
        project_id: Some(PROJECT),
        prompt: PROMPT,
        now: worked_example::Now::default(),
        held: &[],
        held_versions: None,
        placed_versions: None,
        held_tags: &[],
        limit: 5,
        content_only,
        audience: SessionAudience::Operator,
    }
}

struct Reminder {
    text: String,
    lesson_ids: Vec<i64>,
    topic_withheld: i32,
}

async fn proxy_reminder(
    snapshot: &LessonSnapshot,
    recall_injector_enabled: bool,
) -> anyhow::Result<Reminder> {
    let cfg = RemindersConfig {
        inject_lessons: true,
        max_lessons_to_inject: 1,
        ..Default::default()
    };
    let body = serde_json::to_vec(&serde_json::json!({
        "messages": [{"role": "user", "content": [{"type": "text", "text": PROMPT}]}]
    }))?;
    let session = uuid::Uuid::new_v4().to_string();
    let counted = apply_session_lessons_counted(
        SessionLessonsRequest {
            body_bytes: &body,
            session_id: &session,
            project_id: Some(PROJECT),
            is_tool_loop: false,
            turn_origin: &TurnOrigin::PrimaryFirst,
            snapshot,
            cfg: &cfg,
            recall_injector_enabled,
            request_id: RequestId::next(),
            push_deps: &noop_push_deps(),
            audience: SessionAudience::Operator,
        },
        &[],
        None,
    )
    .await;
    let topic_withheld = counted
        .supply
        .ok_or_else(|| anyhow::anyhow!("the proxy route counted nothing"))?
        .tally
        .topic_withheld;
    let (text, lesson_ids) = match counted.outcome {
        RemindersOutcome::Appended {
            reminder_text,
            source_finding_ids,
            ..
        } => (reminder_text, source_finding_ids),
        RemindersOutcome::Unchanged => (String::new(), Vec::new()),
        other => return Err(anyhow::anyhow!("unexpected outcome {other:?}")),
    };
    Ok(Reminder {
        text,
        lesson_ids,
        topic_withheld,
    })
}

#[test]
fn shared_lesson_covered_by_a_rule_is_withheld_in_content_only_mode() {
    let snapshot =
        with_covered_shared_lesson(vec![("run the migration on a copy first", None, false)]);

    let withheld = select_counted(ask(&snapshot, true));
    let recall_off = select_counted(ask(&snapshot, false));

    let ids: Vec<i64> = withheld.lessons.iter().map(|lesson| lesson.id).collect();
    assert_eq!(ids, [1]);
    assert_eq!(withheld.tally.topic_withheld, 1);
    assert_eq!(recall_off.lessons.len(), 2);
    assert_eq!(recall_off.tally.topic_withheld, 0);
}

#[tokio::test]
async fn shared_lesson_covered_by_a_rule_is_left_out_of_the_proxy_reminder() -> anyhow::Result<()> {
    let snapshot =
        with_covered_shared_lesson(vec![("run the migration on a copy first", None, false)]);

    let recall_on = proxy_reminder(&snapshot, true).await?;
    let recall_off = proxy_reminder(&snapshot, false).await?;

    let text = &recall_on.text;
    assert!(!text.contains(SHARED_TEXT), "{text}");
    assert!(
        text.contains("run the migration on a copy first"),
        "the withheld lesson took the only place: {text:?}"
    );
    assert_eq!(recall_on.lesson_ids, [1]);
    assert_eq!(recall_on.topic_withheld, 1);
    assert!(
        recall_off.text.contains(SHARED_TEXT),
        "{:?}",
        recall_off.text
    );
    assert_eq!(recall_off.lesson_ids, [SHARED_ID]);
    assert_eq!(recall_off.topic_withheld, 0);
    Ok(())
}

#[tokio::test]
async fn shared_lesson_covered_by_a_rule_alone_leaves_the_proxy_reminder_empty()
-> anyhow::Result<()> {
    let snapshot = with_covered_shared_lesson(Vec::new());

    let reminder = proxy_reminder(&snapshot, true).await?;

    assert_eq!(reminder.text, "");
    assert_eq!(reminder.lesson_ids, Vec::<i64>::new());
    assert_eq!(reminder.topic_withheld, 1);
    Ok(())
}

#[tokio::test]
async fn shared_lesson_covered_by_a_rule_is_left_out_in_its_own_project_too() -> anyhow::Result<()>
{
    let mut snapshot =
        with_covered_shared_lesson(vec![("run the migration on a copy first", None, false)]);
    let mut own = snapshot.shared[0].clone();
    own.topic = Some("shared:merging".to_owned());
    snapshot
        .by_project
        .get_mut(&PROJECT)
        .ok_or_else(|| anyhow::anyhow!("the fixture has no lessons for the project"))?
        .insert(0, own);

    let reminder = proxy_reminder(&snapshot, true).await?;
    let mod_route = select_counted(ask(&snapshot, true));

    let text = &reminder.text;
    assert!(!text.contains(SHARED_TEXT), "{text}");
    assert!(!text.contains("shared:merging"), "{text}");
    assert!(text.contains("run the migration on a copy first"), "{text}");
    assert_eq!(reminder.lesson_ids, [1]);
    assert_eq!(reminder.topic_withheld, 1);
    assert_eq!(mod_route.lessons.len(), 1);
    assert_eq!(mod_route.tally.topic_withheld, 1);
    Ok(())
}

#[tokio::test]
async fn shared_lesson_covered_only_on_another_machine_goes_out() -> anyhow::Result<()> {
    let mut snapshot = with_covered_shared_lesson(Vec::new());
    snapshot.shared_covered = Arc::default();

    let reminder = proxy_reminder(&snapshot, true).await?;
    let mod_route = select_counted(ask(&snapshot, true));

    assert!(reminder.text.contains(SHARED_TEXT), "{:?}", reminder.text);
    assert_eq!(reminder.topic_withheld, 0);
    assert_eq!(mod_route.lessons.len(), 1);
    assert_eq!(mod_route.tally.topic_withheld, 0);
    Ok(())
}

#[test]
fn shared_lesson_covered_by_a_rule_takes_no_catalog_slot() {
    let snapshot = with_covered_shared_lesson(vec![
        ("merge the release branch", Some("merging"), true),
        ("release build steps", Some("releases"), true),
        ("build and merge order", Some("build-order"), true),
    ]);

    let topics = topics_for_prompt(PromptTopics {
        snapshot: &snapshot,
        session: "shared-withheld",
        project_id: Some(PROJECT),
        prompt: "merge the release build",
        limit: MOST_TOPICS,
        audience: SessionAudience::Operator,
    });
    let mut names: Vec<_> = topics.into_iter().map(|line| line.topic).collect();
    names.sort_unstable();

    assert_eq!(names, ["build-order", "merging", "releases"]);
}
