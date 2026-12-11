use super::PersistError;
use super::request_write::RequestEnvelopePrep;
use crate::store::models::InterceptedRequest;

pub struct FinalColumns<'a> {
    pub session_db_id: i64,
    pub project_id: i64,
    pub status_code: &'a str,
    pub request_number: Option<i64>,
    pub predecessor_request_id: Option<i64>,
    pub predecessor_rule: Option<&'a str>,
    pub agent_instance_id: Option<i64>,
    pub operator_turn_id: Option<i64>,
    pub correction_request_id: Option<i64>,
    pub sent_envelope: Option<&'a [u8]>,
    pub sent_message_count: Option<i32>,
}

const INSERT_FINAL_REQUEST_ROW: &str = "INSERT INTO requests.requests (
            id, session_id, project_id,
            method_id, path, model, is_streaming, message_count, is_tool_loop,
            status_id, request_headers, params, request_body, request_body_size,
            last_user_message, human_prompt,
            turn_type_id, turn_origin_id, subagent_persona,
            created_at, completed_at,
            filtered_request_body, agent_instance_id, claude_code_agent_id,
            transformation_manifest, sent_envelope, sent_message_count,
            author_kind_id, request_envelope,
            request_number, predecessor_request_id, predecessor_rule_id,
            operator_turn_id, intercepted, correction_request_id
        )
        OVERRIDING SYSTEM VALUE
        SELECT $1, $2, $3, rm.id, $5, $6, $7, $8, $9, rs.id,
               $11, $12, $13, $14, $15, $16, rtt.id, rto.id, $19,
               $20, $21, $22, $23, $24, $25, $26, $27, ak.id, $29,
               $30, $31, pr.id, $33, $34, $35
        FROM requests.methods rm, requests.statuses rs,
             requests.turn_types rtt, requests.turn_origins rto,
             requests.author_kinds ak
        LEFT JOIN requests.predecessor_rules pr ON pr.code = $32
        WHERE rm.code = $4 AND rs.code = $10
          AND rtt.code = $17 AND rto.code = $18 AND ak.code = $28";

pub async fn insert_final_request_row(
    tx: &mut sqlx::PgConnection,
    req: &InterceptedRequest,
    prep: &RequestEnvelopePrep<'_>,
    columns: &FinalColumns<'_>,
) -> Result<(), PersistError> {
    let inserted = sqlx::query(INSERT_FINAL_REQUEST_ROW)
        .bind(prep.request_id)
        .bind(columns.session_db_id)
        .bind(columns.project_id)
        .bind(&req.method)
        .bind(&req.path)
        .bind(req.model.as_deref())
        .bind(req.is_streaming)
        .bind(prep.message_count)
        .bind(req.is_tool_loop)
        .bind(columns.status_code)
        .bind(&prep.request_headers)
        .bind(&prep.params)
        .bind(prep.stored_body_bytes)
        .bind(prep.request_body_size)
        .bind(&req.last_user_message)
        .bind(&req.human_prompt)
        .bind(&req.turn_type)
        .bind(&req.turn_origin)
        .bind(req.subagent_persona.as_deref())
        .bind(req.created_at)
        .bind(req.completed_at)
        .bind(prep.filtered_request_body_bytes)
        .bind(columns.agent_instance_id)
        .bind(req.claude_code_agent_id.as_deref())
        .bind(req.transformation_manifest.as_ref())
        .bind(columns.sent_envelope)
        .bind(columns.sent_message_count)
        .bind(prep.author_kind_code)
        .bind(prep.request_envelope.as_deref())
        .bind(columns.request_number)
        .bind(columns.predecessor_request_id)
        .bind(columns.predecessor_rule)
        .bind(columns.operator_turn_id)
        .bind(req.intercepted)
        .bind(columns.correction_request_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if inserted != 1 {
        return Err(not_inserted(req, prep, columns));
    }
    Ok(())
}

fn not_inserted(
    req: &InterceptedRequest,
    prep: &RequestEnvelopePrep<'_>,
    columns: &FinalColumns<'_>,
) -> PersistError {
    PersistError::DataInvariant(format!(
        "request {} was not inserted: method {:?}, status {:?}, turn type {:?}, turn origin {:?} \
         or author kind {:?} has no code row",
        prep.request_id,
        req.method,
        columns.status_code,
        req.turn_type,
        req.turn_origin,
        prep.author_kind_code,
    ))
}
