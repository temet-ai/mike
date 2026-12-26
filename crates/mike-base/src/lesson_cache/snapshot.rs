use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use arc_swap::ArcSwap;

use super::marks::ChangeMark;
use super::relevance::LessonRelevance;
use crate::state_store::{MemoKind, MemoView, Read};

pub type LessonCache = Arc<ArcSwap<LessonSnapshot>>;

static CLIENT_SERVED: MemoView<bool> = MemoView::new(MemoKind::AgentLessonsClient);
static PROXY_GIVEN: MemoView<bool> = MemoView::new(MemoKind::AgentLessonsProxy);

pub type Repeats = HashMap<i64, HashSet<i64>>;

#[derive(Debug, Default, Clone)]
pub struct LessonSnapshot {
    pub shared: Vec<InjectableLesson>,
    pub relevance: Arc<LessonRelevance>,
    pub by_project: HashMap<i64, Vec<InjectableLesson>>,
    pub by_agent: HashMap<i64, Vec<InjectableLesson>>,
    pub persona_alias_map: HashMap<String, i64>,
    pub topic_withheld: Arc<HashSet<i64>>,
    pub shared_covered: Arc<HashSet<i64>>,
    pub repeats: Arc<Repeats>,
    pub lessons_fingerprint: Option<ChangeMark>,
    pub sessions_fingerprint: Option<ChangeMark>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LessonRoute {
    #[default]
    Injection,
    Standing,
    Covered,
}

impl LessonRoute {
    pub fn from_code(code: Option<&str>) -> Self {
        match code {
            Some("standing") => Self::Standing,
            Some("covered") => Self::Covered,
            _ => Self::Injection,
        }
    }

    pub fn is_injection(self) -> bool {
        self == Self::Injection
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Injection => "injection",
            Self::Standing => "standing",
            Self::Covered => "covered",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LessonAudience {
    Operator,
    Any,
    StageRole(String),
}

impl LessonAudience {
    pub fn from_code(code: Option<&str>) -> Option<Self> {
        match code {
            Some("operator") => Some(Self::Operator),
            Some("any") => Some(Self::Any),
            _ => None,
        }
    }

    pub fn of_stored(code: Option<&str>, role: Option<String>) -> Option<Self> {
        role.map(Self::StageRole).or_else(|| Self::from_code(code))
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Operator => "operator",
            Self::Any => "any",
            Self::StageRole(_) => "stage_role",
        }
    }
}

#[derive(Debug, Clone)]
pub struct InjectableLesson {
    pub id: i64,
    pub kind: String,
    pub text: String,
    pub topic: Option<String>,
    pub agent_id: Option<i64>,
    pub revision: i32,
    pub route: LessonRoute,
    pub source_session: Option<String>,
    pub audience: Option<LessonAudience>,
    pub situational: bool,
}

impl InjectableLesson {
    pub fn recorded_by(&self, session: &str) -> bool {
        self.source_session
            .as_deref()
            .is_some_and(|source| source.eq_ignore_ascii_case(session))
    }
}

impl LessonSnapshot {
    pub fn withholds_content(&self, lesson: &InjectableLesson) -> bool {
        lesson.topic.is_some() && self.topic_withheld.contains(&lesson.id)
    }

    pub fn shared_is_covered(&self, lesson: &InjectableLesson) -> bool {
        lesson.topic.is_none() && self.shared_covered.contains(&lesson.id)
    }

    pub fn newer_repeats(&self, lesson_id: i64) -> Option<&HashSet<i64>> {
        self.repeats.get(&lesson_id)
    }

    pub fn state_the_same_rule(&self, a: i64, b: i64) -> bool {
        let newer = |older: i64, id: i64| {
            self.newer_repeats(older)
                .is_some_and(|newer| newer.contains(&id))
        };
        newer(a, b) || newer(b, a)
    }

    pub fn without_repeats<'a>(
        &self,
        chosen: Vec<&'a InjectableLesson>,
    ) -> Vec<&'a InjectableLesson> {
        let sure: HashSet<i64> = chosen
            .iter()
            .filter(|lesson| !lesson.situational)
            .map(|lesson| lesson.id)
            .collect();
        let every: HashSet<i64> = chosen.iter().map(|lesson| lesson.id).collect();
        chosen
            .into_iter()
            .filter(|lesson| {
                let in_its_place = if lesson.situational { &every } else { &sure };
                !self.repeats_one_of(lesson.id, in_its_place)
            })
            .collect()
    }

    pub fn repeats_one_of(&self, lesson_id: i64, newer: &HashSet<i64>) -> bool {
        self.newer_repeats(lesson_id)
            .is_some_and(|repeats| !repeats.is_disjoint(newer))
    }

    pub fn for_project(&self, project_id: Option<i64>) -> &[InjectableLesson] {
        project_id
            .and_then(|id| self.by_project.get(&id))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn agent_lessons_for(&self, agent_id: i64) -> &[InjectableLesson] {
        self.by_agent
            .get(&agent_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn resolve_persona(&self, persona: &str) -> Option<i64> {
        self.persona_alias_map.get(&persona.to_lowercase()).copied()
    }

    pub fn mark_agent_lesson_injected(&self, session_id: &str, persona: &str) -> bool {
        let persona = persona.to_lowercase();
        match PROXY_GIVEN.get(session_id, &persona) {
            Read::Known(None) => {
                PROXY_GIVEN.put(session_id, &persona, true, None);
                true
            }
            Read::Known(Some(_)) | Read::Unknown => false,
        }
    }

    pub fn mark_agent_lesson_served_by_client(&self, session_id: &str, agent_type: &str) -> bool {
        let agent_type = agent_type.to_lowercase();
        CLIENT_SERVED.put(session_id, &agent_type, true, None);
        let fresh = PROXY_GIVEN.get(session_id, &agent_type);
        if matches!(fresh, Read::Known(Some(_))) {
            return false;
        }
        PROXY_GIVEN.put(session_id, &agent_type, true, None);
        !fresh.is_unknown()
    }

    pub fn agent_lesson_served_by_client(&self, session_id: &str, persona: &str) -> bool {
        let persona = persona.to_lowercase();
        let agent = self.resolve_persona(&persona);
        let Read::Known(Some(served)) = CLIENT_SERVED.entries(session_id) else {
            return true;
        };
        served.iter().any(|(served, _)| {
            *served == persona || agent.is_some() && self.resolve_persona(served) == agent
        })
    }

    pub fn session_agent_lessons_served_by_client(&self, session_id: &str) -> bool {
        match CLIENT_SERVED.entries(session_id) {
            Read::Known(served) => served.is_some_and(|served| !served.is_empty()),
            Read::Unknown => true,
        }
    }

    pub fn project_count(&self) -> usize {
        self.by_project.len()
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn from_pairs<I>(entries: I) -> Self
    where
        I: IntoIterator<Item = (i64, Vec<(String, String)>)>,
    {
        let mut next_id = 0i64;
        let by_project = entries
            .into_iter()
            .map(|(project, lessons)| {
                let lessons = lessons
                    .into_iter()
                    .map(|(kind, text)| {
                        next_id += 1;
                        InjectableLesson {
                            id: next_id,
                            kind,
                            text,
                            topic: None,
                            agent_id: None,
                            revision: 1,
                            route: LessonRoute::Injection,
                            source_session: None,
                            audience: Some(LessonAudience::Any),
                            situational: false,
                        }
                    })
                    .collect();
                (project, lessons)
            })
            .collect();
        Self {
            by_project,
            ..Default::default()
        }
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn from_topic_fixtures(project: i64, lessons: Vec<(&str, Option<&str>, bool)>) -> Self {
        let mut withheld = HashSet::new();
        let injectable = lessons
            .into_iter()
            .zip(1i64..)
            .map(|((text, topic, is_withheld), id)| {
                if is_withheld {
                    withheld.insert(id);
                }
                InjectableLesson {
                    id,
                    kind: "convention".to_owned(),
                    text: text.to_owned(),
                    topic: topic.map(str::to_owned),
                    agent_id: None,
                    revision: 1,
                    route: LessonRoute::Injection,
                    source_session: None,
                    audience: Some(LessonAudience::Any),
                    situational: false,
                }
            })
            .collect();
        Self {
            by_project: HashMap::from([(project, injectable)]),
            topic_withheld: Arc::new(withheld),
            ..Default::default()
        }
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn from_agent_fixtures<A, L>(aliases: A, agent_lessons: L) -> Self
    where
        A: IntoIterator<Item = (String, i64)>,
        L: IntoIterator<Item = (i64, Vec<(String, String)>)>,
    {
        let persona_alias_map = aliases
            .into_iter()
            .map(|(persona, agent_id)| (persona.to_lowercase(), agent_id))
            .collect();
        let mut next_id = 0i64;
        let by_agent = agent_lessons
            .into_iter()
            .map(|(agent_id, lessons)| {
                let lessons = lessons
                    .into_iter()
                    .map(|(kind, text)| {
                        next_id += 1;
                        InjectableLesson {
                            id: next_id,
                            kind,
                            text,
                            topic: None,
                            agent_id: Some(agent_id),
                            revision: 1,
                            route: LessonRoute::Injection,
                            source_session: None,
                            audience: Some(LessonAudience::Any),
                            situational: false,
                        }
                    })
                    .collect();
                (agent_id, lessons)
            })
            .collect();
        Self {
            by_agent,
            persona_alias_map,
            ..Default::default()
        }
    }
}
