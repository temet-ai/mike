use crate::lesson_delivery::worked_example::is_worked_example;
use crate::lesson_situation::{has_situation, last_part};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use std::collections::{HashMap, HashSet};

use crate::store::persistence::agents::AgentAlias;
use crate::store::persistence::generation_memo::NamedGenerations;
use crate::store::persistence::lessons::{ChangeMark, InjectableLessonRow};
use crate::store::persistence::{PersistError, PersistHandle};

pub use crate::lesson_cache::snapshot::{
    InjectableLesson, LessonAudience, LessonCache, LessonRoute, LessonSnapshot, Repeats,
};

pub struct LessonSet {
    pub fingerprint: ChangeMark,
    pub by_project: HashMap<i64, Vec<InjectableLesson>>,
    pub by_agent: HashMap<i64, Vec<InjectableLesson>>,
    pub repeats: Repeats,
}

pub async fn load_changed_lessons(
    persist: &PersistHandle,
    previous: Option<ChangeMark>,
) -> Result<Option<LessonSet>, PersistError> {
    let fingerprint = persist.lessons().injectable_lessons_fingerprint().await?;
    if previous == Some(fingerprint) {
        return Ok(None);
    }
    let rows = persist.lessons().list_project_injectable_lessons().await?;
    let repeats = never_an_example(
        persist.lessons().lessons_that_repeat_another().await?,
        &rows,
    );
    let (by_project, by_agent) = group_injectable(rows);
    Ok(Some(LessonSet {
        fingerprint,
        by_project,
        by_agent,
        repeats,
    }))
}

pub(super) fn never_an_example(mut repeats: Repeats, rows: &[InjectableLessonRow]) -> Repeats {
    let examples: HashSet<i64> = rows
        .iter()
        .filter(|row| is_worked_example(row.topic.as_deref()))
        .map(|row| row.id)
        .collect();
    for newer in repeats.values_mut() {
        newer.retain(|id| !examples.contains(id));
    }
    repeats.retain(|_, newer| !newer.is_empty());
    repeats
}

pub(super) fn group_injectable(
    rows: Vec<InjectableLessonRow>,
) -> (
    HashMap<i64, Vec<InjectableLesson>>,
    HashMap<i64, Vec<InjectableLesson>>,
) {
    let mut by_project: HashMap<i64, Vec<InjectableLesson>> = HashMap::new();
    let mut by_agent: HashMap<i64, Vec<InjectableLesson>> = HashMap::new();
    for row in rows {
        let project_name = last_part(&row.project_path);
        let is_example = is_worked_example(row.topic.as_deref());
        let waits = is_example || row.only_for_prompts;
        let situational = has_situation(&row.text, project_name, waits);
        let lesson = InjectableLesson {
            id: row.id,
            kind: row.kind,
            text: row.text,
            topic: row.topic,
            agent_id: row.agent_id,
            revision: row.revision,
            route: LessonRoute::from_code(row.route.as_deref()),
            source_session: row.source_session,
            audience: LessonAudience::of_stored(row.audience.as_deref(), row.audience_role),
            situational,
        };
        if let Some(agent_id) = lesson.agent_id.filter(|_| !is_example) {
            by_agent.entry(agent_id).or_default().push(lesson.clone());
        }
        by_project.entry(row.project_id).or_default().push(lesson);
    }
    (by_project, by_agent)
}

struct AgentAliases;

impl NamedGenerations for AgentAliases {
    const NAMES: &'static [&'static str] = &["agents"];
}

struct TopicWithheld;

impl NamedGenerations for TopicWithheld {
    const NAMES: &'static [&'static str] = &["lessons", "skill_installs", "agents"];
}

pub async fn load_persona_alias_map(
    persist: &PersistHandle,
) -> Result<HashMap<String, i64>, PersistError> {
    persist
        .kept_while_named_generations_hold::<AgentAliases, _, _, _>(|| async {
            Ok(persona_alias_map_from_rows(
                persist.fetch_resolution_map().await?,
            ))
        })
        .await
}

fn persona_alias_map_from_rows(aliases: Vec<AgentAlias>) -> HashMap<String, i64> {
    let (names, others): (Vec<AgentAlias>, Vec<AgentAlias>) =
        aliases.into_iter().partition(|a| a.kind == "name");
    others
        .into_iter()
        .chain(names)
        .map(|a| (a.alias.to_lowercase(), a.agent_id))
        .collect()
}

pub async fn load_topic_withheld(persist: &PersistHandle) -> Result<HashSet<i64>, PersistError> {
    persist
        .kept_while_named_generations_hold::<TopicWithheld, _, _, _>(|| async {
            let ids = persist
                .lessons()
                .list_topic_lessons_withheld_from_content()
                .await?;
            Ok(ids.into_iter().collect())
        })
        .await
}
