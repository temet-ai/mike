use super::PersistError;
use super::capture_repo::CaptureDb;

impl CaptureDb<'_> {
    pub(crate) async fn set_up_new_session(&self, session_id: &str) {
        self.note_session_arrived();
        let hooked = match (session_id.parse::<uuid::Uuid>(), self.new_session_hook()) {
            (Ok(session_uuid), Some(hook)) => hook.on_new_session(self, session_uuid).await,
            _ => Ok(()),
        };
        match hooked {
            Ok(()) => self.mark_session_set_up(session_id),
            Err(e) => tracing::warn!(
                session_id = %session_id,
                error = %e,
                "insert_request_initial: auto-enrol failed (best-effort)"
            ),
        }
    }

    pub(crate) async fn reconcile_after_commit(
        &self,
        request_db_id: i64,
        wire_ids: &[String],
        inherits_turn: bool,
    ) {
        if wire_ids.is_empty() && !inherits_turn {
            return;
        }
        let result: Result<(), PersistError> = async {
            let mut tx = self.pool.begin().await?;
            if !wire_ids.is_empty() {
                super::turn_lifecycle::reconcile_dispatch_results(&mut tx, wire_ids).await?;
            }
            if inherits_turn {
                super::turn_lifecycle::attribute_inherited_requests(&mut tx, request_db_id).await?;
            }
            tx.commit().await?;
            Ok(())
        }
        .await;
        if let Err(e) = result {
            tracing::warn!(
                request_id = request_db_id,
                error = %e,
                "insert_request_initial: turn-attribution reconciliation failed (best-effort)"
            );
        }
    }
}
