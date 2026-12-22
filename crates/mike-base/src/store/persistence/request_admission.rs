use super::request_write::resolve_capture_session_and_project;
use super::session_tree::SightedVia;
use super::{PersistError, PersistHandle};
use crate::session_state::request_facts::RequestFacts;
use crate::store::models::InterceptedRequest;

impl PersistHandle {
    pub async fn admit_capture_session(
        &self,
        req: &InterceptedRequest,
        is_new_session: bool,
    ) -> Result<i64, PersistError> {
        crate::metrics::time_db("admit_capture_session", async move {
            let req = super::text_sanitize::request_with_clean_text(req);
            let req = req.as_ref();
            let is_new_session = is_new_session && !self.session_set_up(&req.session_id);
            let sighting = self.sighting_of(&req.session_id, SightedVia::Capture)?;
            let ticket = self.admission_ticket(sighting.session_uuid);
            let session_epoch = self.session_epoch();
            let mut tx = self.pool.begin().await?;
            let admission = resolve_capture_session_and_project(&mut tx, req, sighting).await?;
            let (session_db_id, _) = admission.ids();
            mark_session_pending(&mut tx, session_db_id, req).await?;
            tx.commit().await?;
            self.remember_committed_session(session_epoch, &req.session_id, session_db_id);
            self.publish_admitted_place(&req.session_id, ticket, &admission);
            if is_new_session {
                self.set_up_new_session(&req.session_id).await;
            }
            Ok(session_db_id)
        })
        .await
    }

    pub async fn next_request_number(&self, session_db_id: i64) -> Result<i64, PersistError> {
        let mut conn = self.pool.acquire().await?;
        next_request_number(&mut conn, session_db_id).await
    }
}

pub async fn next_request_number(
    conn: &mut sqlx::PgConnection,
    session_db_id: i64,
) -> Result<i64, PersistError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT COALESCE(max(request_number), 0) + 1 AS "next!"
             FROM requests.requests
            WHERE session_id = $1 AND request_number IS NOT NULL"#,
        session_db_id,
    )
    .fetch_one(&mut *conn)
    .await?)
}

async fn mark_session_pending(
    tx: &mut sqlx::PgConnection,
    session_db_id: i64,
    req: &InterceptedRequest,
) -> Result<(), PersistError> {
    let facts = RequestFacts::of(req);
    sqlx::query!(
        "UPDATE sessions.sessions
         SET last_seen   = GREATEST(last_seen, $2),
             last_status = 'Pending',
             client = CASE WHEN $3 AND $2 > coalesce(request_facts_at, '-infinity')
                           THEN coalesce($4, client) ELSE client END,
             client_version = CASE WHEN $3 AND $2 > coalesce(request_facts_at, '-infinity')
                                   THEN coalesce($5, client_version) ELSE client_version END,
             model = CASE WHEN $3 AND $2 > coalesce(request_facts_at, '-infinity')
                          THEN coalesce($6, model) ELSE model END,
             request_facts_at = CASE WHEN $3 AND $2 > coalesce(request_facts_at, '-infinity')
                                     THEN $2 ELSE request_facts_at END
         WHERE id = $1
           AND (last_status IS DISTINCT FROM 'Pending' OR last_seen < $2
                OR ($3 AND $2 > coalesce(request_facts_at, '-infinity')))",
        session_db_id,
        req.created_at,
        facts.main_lane,
        facts.client.as_deref(),
        facts.client_version.as_deref(),
        facts.model.as_deref(),
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}
