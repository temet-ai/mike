use crate::store::persistence::PersistError;
use crate::store::persistence::session_tree::{Admission, Sighting, admit};
use chrono::{DateTime, Utc};

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct FlowAdmissionEvidence {
    pub capture_version: i32,
    pub admitted_at: DateTime<Utc>,
    pub producer: String,
    pub hook_event_name: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowAdmissionResult {
    pub evidence: Option<FlowAdmissionEvidence>,
}

pub async fn resolve_registration_session(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    sighting: &Sighting,
) -> Result<(Admission, FlowAdmissionResult), PersistError> {
    let admission = admit(tx, sighting).await?;
    let row = existing_session(tx, sighting.session_uuid)
        .await?
        .ok_or_else(|| {
            PersistError::DataInvariant(
                "an admitted session row is missing from its transaction".into(),
            )
        })?;
    Ok((admission, row.result()))
}

struct AdmissionRow {
    flow_capture_version: Option<i32>,
    flow_admitted_at: Option<DateTime<Utc>>,
    flow_producer: Option<String>,
    flow_hook_event_name: Option<String>,
    flow_start_source: Option<String>,
}

impl AdmissionRow {
    fn result(self) -> FlowAdmissionResult {
        let evidence = match (
            self.flow_capture_version,
            self.flow_admitted_at,
            self.flow_producer,
            self.flow_hook_event_name,
            self.flow_start_source,
        ) {
            (
                Some(capture_version),
                Some(admitted_at),
                Some(producer),
                Some(hook_event_name),
                Some(source),
            ) => Some(FlowAdmissionEvidence {
                capture_version,
                admitted_at,
                producer,
                hook_event_name,
                source,
            }),
            _ => None,
        };
        FlowAdmissionResult { evidence }
    }
}

async fn existing_session(
    tx: &mut sqlx::PgConnection,
    session: uuid::Uuid,
) -> Result<Option<AdmissionRow>, PersistError> {
    Ok(sqlx::query_as!(
        AdmissionRow,
        "SELECT flow_capture_version, flow_admitted_at, flow_producer,
                flow_hook_event_name, flow_start_source
         FROM sessions.sessions WHERE session_uuid = $1 FOR UPDATE",
        session,
    )
    .fetch_optional(tx)
    .await?)
}
