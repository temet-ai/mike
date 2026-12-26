use std::sync::Arc;

use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

use crate::store::RequestStore;
use crate::store::models::{HeldStreamBlock, RequestId};
use crate::store::persistence::PersistHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Text,
    Thinking,
    ToolUse,
}

impl BlockKind {
    fn code(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Thinking => "thinking",
            Self::ToolUse => "tool_use",
        }
    }
}

#[derive(Default)]
pub struct BlockAccumulator {
    kind: Option<BlockKind>,
    content: String,
    signature: Option<String>,
    pub next_seq_ord: i32,
}

pub struct BlockWriteTarget<'a> {
    pub persist: &'a Option<PersistHandle>,
    pub store: &'a Arc<RwLock<RequestStore>>,
    pub request_id: RequestId,
}

impl BlockAccumulator {
    pub async fn switch_to(&mut self, kind: BlockKind, target: &BlockWriteTarget<'_>) {
        if self.kind == Some(kind) {
            return;
        }
        self.flush(target).await;
        self.kind = Some(kind);
    }

    pub fn push_text(&mut self, text: &str) {
        self.content.push_str(text);
    }

    pub fn set_signature(&mut self, signature: String) {
        self.signature = Some(signature);
    }

    pub async fn flush(&mut self, target: &BlockWriteTarget<'_>) {
        let Some(kind) = self.kind.take() else {
            self.reset_block_state();
            return;
        };
        if kind == BlockKind::ToolUse {
            self.reset_block_state();
            return;
        }
        let content = std::mem::take(&mut self.content);
        let signature = self.signature.take();
        let seq_ord = self.next_seq_ord;
        self.next_seq_ord = self.next_seq_ord.saturating_add(1);
        write_stream_block_row(
            target,
            seq_ord,
            kind.code(),
            &content,
            signature.as_deref(),
            None,
        )
        .await;
    }

    pub async fn write_tool_use_block(
        &mut self,
        target: &BlockWriteTarget<'_>,
        wire_tool_use_id: &str,
    ) {
        self.flush(target).await;
        let seq_ord = self.next_seq_ord;
        self.next_seq_ord = self.next_seq_ord.saturating_add(1);
        write_stream_block_row(
            target,
            seq_ord,
            BlockKind::ToolUse.code(),
            "",
            None,
            Some(wire_tool_use_id),
        )
        .await;
    }

    fn reset_block_state(&mut self) {
        self.content.clear();
        self.signature = None;
    }
}

async fn write_stream_block_row(
    target: &BlockWriteTarget<'_>,
    seq_ord: i32,
    block_type: &str,
    content: &str,
    signature: Option<&str>,
    wire_tool_use_id: Option<&str>,
) {
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    let held = HeldStreamBlock {
        seq_ord,
        block_type: block_type.to_string(),
        content: content.to_string(),
        phase: None,
        signature: signature.map(str::to_string),
        wire_tool_use_id: wire_tool_use_id.map(str::to_string),
        content_sha256: hex::encode(hasher.finalize()),
        arrived_at: chrono::Utc::now(),
    };
    let mut s = target.store.write().await;
    s.update(&target.request_id, |req| {
        req.stream_blocks.push(held);
    });
}

#[cfg(test)]
#[path = "block_writer_tests.rs"]
mod block_writer_tests;
