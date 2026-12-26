use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

use super::check_output::{OUTPUT_CHARS, excerpt, result_text};
use crate::launch::fleet::background_result::launched_in_background;
use crate::llm::decisions::text::tail_chars;
use crate::store::persistence::fleet::TreeResultRow;
use crate::work_items::parse::parse_launch;
use crate::workspace::inside::open_regular;

const READ_BYTES: u64 = 4 * OUTPUT_CHARS as u64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutput {
    BeingStored,
    Printed(String),
    StillRunning,
    Lost { failed: bool },
}

impl RunOutput {
    pub fn printed(&self) -> &str {
        match self {
            Self::Printed(text) => text,
            _ => "",
        }
    }
}

pub async fn output_of(row: &TreeResultRow) -> RunOutput {
    let Some(content) = &row.content else {
        return RunOutput::BeingStored;
    };
    if !launched_in_background(row) {
        return RunOutput::Printed(excerpt(content));
    }
    if row.finished_at.is_none() {
        return RunOutput::StillRunning;
    }
    match printed_to_file(&result_text(content)).await {
        Some(printed) => RunOutput::Printed(printed),
        None => RunOutput::Lost {
            failed: row.is_error == Some(true),
        },
    }
}

async fn printed_to_file(launch_message: &str) -> Option<String> {
    let launch = parse_launch("Bash", launch_message)?;
    let path = PathBuf::from(launch.output_path?);
    if path.file_name()?.to_str()? != format!("{}.output", launch.task_id) {
        return None;
    }
    let read = tokio::task::spawn_blocking(move || end_of(&path)).await;
    match read.ok()? {
        Ok(text) => Some(tail_chars(text.trim(), OUTPUT_CHARS).to_owned()),
        Err(error) => {
            tracing::warn!(task = %launch.task_id, %error, "leaf judge: a background command's output file could not be read");
            None
        }
    }
}

fn end_of(path: &std::path::Path) -> anyhow::Result<String> {
    let mut file = open_regular(path)?;
    let from = file.metadata()?.len().saturating_sub(READ_BYTES);
    file.seek(SeekFrom::Start(from))?;
    let mut tail = Vec::new();
    file.take(READ_BYTES).read_to_end(&mut tail)?;
    Ok(String::from_utf8_lossy(&tail).into_owned())
}
