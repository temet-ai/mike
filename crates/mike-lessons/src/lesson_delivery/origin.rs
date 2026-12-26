use serde_json::json;

use super::LESSONS_HEADING;
use super::held::{HeldTag, parse_tag};
use crate::client_text::client_texts;
use crate::lesson_cache::InjectableLesson;
use crate::store::persistence::supplied_items::AsSent;
use crate::wire::manifest::{ManifestBuilder, UnchangedStage};
use crate::wire::system_reminder::CLOSE;

pub const MOD_LESSONS_STAGE: &str = "mod_lessons";
pub const MOD_LESSONS_REASON: &str = "lessons_added_by_mod";
pub const STEP_NOTICE: &str = "[mike supplied for the next step]";
pub const TETHER_LESSON_PREFIX: &str = "Lesson recorded from earlier sessions in this project ";

pub fn mod_lesson_ids(body: &[u8]) -> Vec<i64> {
    let mut ids = heading_block_ids(body);
    for id in tether_line_ids(body) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

pub fn tether_line_ids(body: &[u8]) -> Vec<i64> {
    ids_of(&tether_lines(body))
}

pub fn heading_block_ids(body: &[u8]) -> Vec<i64> {
    ids_of(&heading_block_lines(body))
}

fn ids_of(lines: &[LessonLine]) -> Vec<i64> {
    let mut ids = Vec::new();
    for line in lines {
        if !ids.contains(&line.tag.id) {
            ids.push(line.tag.id);
        }
    }
    ids
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LessonLine {
    tag: HeldTag,
    after_tag: String,
    at_step: bool,
}

impl LessonLine {
    fn read(text: &str) -> Option<Self> {
        let line = text.lines().next()?;
        let found = parse_tag(line.as_bytes(), 0)?;
        Some(Self {
            tag: found.tag,
            after_tag: line[found.end..].to_owned(),
            at_step: false,
        })
    }

    pub fn lesson_id(&self) -> i64 {
        self.tag.id
    }

    pub fn as_sent(&self) -> Option<AsSent> {
        let (_, said) = self.after_tag.trim_start().split_once(']')?;
        let said = said.strip_prefix(':').unwrap_or(said);
        let said = said.split(CLOSE).next().unwrap_or(said).trim();
        (!said.is_empty()).then(|| AsSent {
            text: said.to_owned(),
            revision: self.tag.revision,
            at_step: self.at_step,
        })
    }

    pub fn holds(&self, lesson: &InjectableLesson) -> bool {
        self.tag.id == lesson.id
            && self
                .tag
                .revision
                .map_or_else(|| self.says(&lesson.text), |held| held == lesson.revision)
    }

    fn says(&self, text: &str) -> bool {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        self.after_tag
            .split_once("]: ")
            .and_then(|(_, said)| said.strip_prefix(&text))
            .map(str::trim_start)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(CLOSE))
    }
}

pub fn lesson_lines(body: &[u8]) -> Vec<LessonLine> {
    let mut lines = heading_block_lines(body);
    lines.extend(tether_lines(body));
    lines
}

pub fn tether_lines(body: &[u8]) -> Vec<LessonLine> {
    let mut lines = Vec::new();
    for text in client_texts(body, TETHER_LESSON_PREFIX) {
        for (before, line) in text.lines_around(TETHER_LESSON_PREFIX) {
            lines.extend(LessonLine::read(line).map(|line| LessonLine {
                at_step: before.ends_with(STEP_NOTICE),
                ..line
            }));
        }
    }
    lines
}

pub fn heading_block_lines(body: &[u8]) -> Vec<LessonLine> {
    let mut lines = Vec::new();
    for text in client_texts(body, LESSONS_HEADING) {
        for block in text.lines_after(LESSONS_HEADING) {
            let block = block.strip_prefix('\n').unwrap_or_default();
            lines.extend(block.lines().map_while(LessonLine::read));
        }
    }
    lines
}

pub fn label_mod_lessons(body: &[u8], manifest: &mut ManifestBuilder) -> Vec<i64> {
    let ids = mod_lesson_ids(body);
    record_mod_lessons(manifest, &ids);
    ids
}

fn record_mod_lessons(manifest: &mut ManifestBuilder, ids: &[i64]) {
    if ids.is_empty() {
        return;
    }
    manifest.record_unchanged_with(UnchangedStage {
        stage: MOD_LESSONS_STAGE,
        policy_id: MOD_LESSONS_STAGE,
        reason_code: MOD_LESSONS_REASON,
        resolved_parameters: json!({ "origin": "mod", "lesson_ids": ids }),
        targets: Vec::new(),
        detail: None,
    });
}
