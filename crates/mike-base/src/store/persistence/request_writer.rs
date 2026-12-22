use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use super::{PersistError, PersistHandle};
use crate::store::models::InterceptedRequest;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HeldPolicy {
    #[default]
    Hold,
    HoldForDispatch,
    WriteNow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recorded {
    Written(RecordedRow),
    HeldForDispatch,
    HeldForPlacement(Instant),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedRow {
    pub row_id: i64,
    pub title: Option<String>,
    pub closed_turn_id: Option<i64>,
    pub resolved_dispatch_ids: Vec<String>,
}

pub type WriterFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, PersistError>> + Send + 'a>>;

pub trait RequestWriter: Send + Sync {
    fn record_request<'a>(
        &'a self,
        persist: &'a PersistHandle,
        req: &'a InterceptedRequest,
        held: HeldPolicy,
    ) -> WriterFuture<'a, Recorded>;

    fn admit_capture_session<'a>(
        &'a self,
        persist: &'a PersistHandle,
        req: &'a InterceptedRequest,
        is_new_session: bool,
    ) -> WriterFuture<'a, i64>;
}

#[derive(Default)]
struct RequestWriterSlot(OnceLock<Arc<dyn RequestWriter>>);

impl PersistHandle {
    pub fn set_request_writer(&self, writer: Arc<dyn RequestWriter>) {
        if self.memo::<RequestWriterSlot>().0.set(writer).is_err() {
            tracing::debug!("a request writer was already installed on this handle");
        }
    }

    pub fn request_writer(&self) -> Result<Arc<dyn RequestWriter>, PersistError> {
        self.memo::<RequestWriterSlot>()
            .0
            .get()
            .cloned()
            .ok_or(PersistError::RequestWriterMissing)
    }
}
