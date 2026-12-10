use std::collections::HashMap;

use crate::store::persistence::PersistError;

pub const TOOL_LINE_BYTES: usize = 200;
const MORE: &str = "…";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpanTurn {
    pub turn_id: i64,
    pub opened_by: Option<String>,
    pub opening: String,
    pub final_reply: String,
    pub files: Vec<String>,
    pub tool_calls: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Spans {
    pub turns: Vec<SpanTurn>,
    pub tool_calls: HashMap<i64, Vec<String>>,
}

impl Spans {
    pub fn calls_of(&self, turn_id: i64) -> Vec<String> {
        self.tool_calls.get(&turn_id).cloned().unwrap_or_default()
    }

    pub fn span(&self, ids: &[i64]) -> Vec<SpanTurn> {
        self.turns
            .iter()
            .filter(|turn| ids.contains(&turn.turn_id))
            .map(|turn| SpanTurn {
                tool_calls: self.calls_of(turn.turn_id),
                ..turn.clone()
            })
            .collect()
    }
}

pub fn cut_bytes(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max.saturating_sub(MORE.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{MORE}", &text[..end])
}

pub fn tool_line(name: &str, path: Option<&str>, arg: Option<&str>) -> String {
    let main = arg
        .or(path)
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "));
    let line = match main {
        Some(main) if !main.is_empty() => format!("{name} {main}"),
        _ => name.to_owned(),
    };
    cut_bytes(&line, TOOL_LINE_BYTES)
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn supply_spans(
        self,
        supplied_turns: &[i64],
        span_turns: &[i64],
    ) -> Result<Spans, PersistError> {
        let mut spans = Spans::default();
        if !span_turns.is_empty() {
            let rows = sqlx::query_file!(
                "src/store/persistence/supplied_items/span_turns.sql",
                span_turns
            )
            .fetch_all(self.pool())
            .await?;
            spans.turns = rows
                .into_iter()
                .map(|r| SpanTurn {
                    turn_id: r.id,
                    opened_by: r.opened_by,
                    opening: r.opening.unwrap_or_default(),
                    final_reply: r.final_assistant_text.unwrap_or_default(),
                    files: r.files_touched.unwrap_or_default(),
                    tool_calls: Vec::new(),
                })
                .collect();
        }
        let all: Vec<i64> = supplied_turns.iter().chain(span_turns).copied().collect();
        let calls = sqlx::query_file!(
            "src/store/persistence/supplied_items/span_tool_calls.sql",
            &all
        )
        .fetch_all(self.pool())
        .await?;
        for c in calls {
            spans
                .tool_calls
                .entry(c.turn_id)
                .or_default()
                .push(tool_line(
                    &c.tool_name,
                    c.file_path.as_deref(),
                    c.arg.as_deref(),
                ));
        }
        Ok(spans)
    }
}
