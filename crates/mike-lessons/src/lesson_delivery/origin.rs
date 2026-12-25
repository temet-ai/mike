use serde_json::json;

use super::LESSONS_HEADING;
use super::held::tag_at;
use crate::client_text::client_texts;
use crate::wire::manifest::{ManifestBuilder, UnchangedStage};

pub const MOD_LESSONS_STAGE: &str = "mod_lessons";
pub const MOD_LESSONS_REASON: &str = "lessons_added_by_mod";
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
    let mut ids = Vec::new();
    for text in client_texts(body, TETHER_LESSON_PREFIX) {
        for line in text.lines_after(TETHER_LESSON_PREFIX) {
            add_tag(line, &mut ids);
        }
    }
    ids
}

pub fn heading_block_ids(body: &[u8]) -> Vec<i64> {
    let mut ids = Vec::new();
    for text in client_texts(body, LESSONS_HEADING) {
        for block in text.lines_after(LESSONS_HEADING) {
            let Some(lines) = block.strip_prefix('\n') else {
                continue;
            };
            for line in lines.lines() {
                if !add_tag(line, &mut ids) {
                    break;
                }
            }
        }
    }
    ids
}

fn add_tag(line: &str, ids: &mut Vec<i64>) -> bool {
    let Some((id, _)) = tag_at(line.as_bytes(), 0) else {
        return false;
    };
    if !ids.contains(&id) {
        ids.push(id);
    }
    true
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
