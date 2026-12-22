use std::collections::HashSet;
use std::ops::Deref;
use std::sync::{Arc, RwLock};

use super::PersistHandle;
use super::request_writer::{HeldPolicy, Recorded, RequestWriter, WriterFuture};
use crate::store::models::InterceptedRequest;

#[derive(Clone, Copy)]
pub struct CaptureDb<'a>(&'a PersistHandle);

impl Deref for CaptureDb<'_> {
    type Target = PersistHandle;

    fn deref(&self) -> &PersistHandle {
        self.0
    }
}

pub trait CapturePersist {
    fn capture_rows(&self) -> CaptureDb<'_>;
}

impl CapturePersist for PersistHandle {
    fn capture_rows(&self) -> CaptureDb<'_> {
        CaptureDb(self)
    }
}

struct CaptureWriter;

impl RequestWriter for CaptureWriter {
    fn record_request<'a>(
        &'a self,
        persist: &'a PersistHandle,
        req: &'a InterceptedRequest,
        held: HeldPolicy,
    ) -> WriterFuture<'a, Recorded> {
        Box::pin(async move { persist.capture_rows().record_request(req, held).await })
    }

    fn admit_capture_session<'a>(
        &'a self,
        persist: &'a PersistHandle,
        req: &'a InterceptedRequest,
        is_new_session: bool,
    ) -> WriterFuture<'a, i64> {
        Box::pin(async move {
            persist
                .capture_rows()
                .admit_capture_session(req, is_new_session)
                .await
        })
    }
}

pub fn install_request_writer(persist: &PersistHandle) {
    persist.set_request_writer(Arc::new(CaptureWriter));
}

#[derive(Default)]
pub struct MainLanePrompts(RwLock<HashSet<i64>>);

impl MainLanePrompts {
    pub fn is_captured(&self, session_db_id: i64) -> bool {
        self.0
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&session_db_id)
    }

    pub fn mark_captured(&self, session_db_id: i64) {
        self.0
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(session_db_id);
    }
}
