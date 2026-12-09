-- Project state (#627): the views that expose project_path also expose the project's id
-- and uuid, appended at the end, so readers key by id while project_path stays a display value.
CREATE OR REPLACE VIEW memory.operator_turns_v AS
 SELECT ot.id,
    ot.session_id,
    s.session_uuid,
    ot.project_id,
    p.project_path,
    ot.start_request_id,
    ot.end_request_id,
    ot.outcome_evidence_request_id,
    oc.code AS outcome,
    ot.user_prompt,
    length(ot.user_prompt) AS prompt_len,
    sr.human_prompt AS start_human_prompt,
    sto.code AS start_turn_origin,
    ot.final_assistant_text,
    ot.tool_call_count,
    ot.tool_error_count,
    ot.weasel_findings_count,
    ot.total_input_tokens,
    ot.total_output_tokens,
    ot.tools_used,
    ot.agents_dispatched,
    ot.files_touched,
    ot.classified_at,
    ot.created_at,
    ot.closed_at,
    ot.embedded_at,
    p.project_uuid
   FROM memory.operator_turns ot
     JOIN sessions.sessions s ON s.id = ot.session_id
     JOIN projects.projects p ON p.id = ot.project_id
     JOIN memory.turn_outcomes oc ON oc.id = ot.outcome_id
     JOIN requests.requests sr ON sr.id = ot.start_request_id
     JOIN requests.turn_origins sto ON sto.id = sr.turn_origin_id;

CREATE OR REPLACE VIEW memory.skill_evidence_v AS
 WITH latest_draft AS (
         SELECT DISTINCT ON (d_1.project_id, d_1.folder) d_1.project_id,
            d_1.folder,
            d_1.id AS draft_id,
            d_1.status,
            d_1.revision,
            d_1.evaluated_at,
            d_1.eval
           FROM memory.skill_drafts d_1
          ORDER BY d_1.project_id, d_1.folder, d_1.lesson_watermark DESC, d_1.revision DESC
        ), latest_live AS (
         SELECT DISTINCT ON (o_1.project_id, o_1.folder) o_1.project_id,
            o_1.folder,
            o_1.first_shipped_on,
            o_1.window_start,
            o_1.window_end,
            o_1.loads,
            o_1.load_sessions,
            o_1.loaded_turns,
            o_1.judged_turns,
            o_1.corrected_turns,
            o_1.base_judged_turns,
            o_1.base_corrected_turns,
            o_1.retired_at,
            o_1.retired_reason,
            o_1.measured_at
           FROM memory.skill_live_outcomes o_1
          ORDER BY o_1.project_id, o_1.folder, o_1.first_shipped_on DESC
        )
 SELECT p.project_path,
    COALESCE(d.project_id, o.project_id) AS project_id,
    COALESCE(d.folder, o.folder) AS folder,
    d.draft_id,
    d.status AS draft_status,
    d.revision AS draft_revision,
    d.evaluated_at,
    (d.eval ->> 'evaluator_version'::text)::integer AS evaluator_version,
    ((d.eval -> 'trigger'::text) ->> 'score'::text)::double precision AS trigger_score,
    ((d.eval -> 'recheck'::text) ->> 'score'::text)::double precision AS patched_trigger_score,
    d.eval #>> '{review,decision}'::text[] AS review_decision,
    d.eval #>> '{review,reason}'::text[] AS review_reason,
    d.eval #>> '{review,overlap}'::text[] AS review_overlap,
    d.eval #>> '{review,belongs_in}'::text[] AS review_belongs_in,
    (d.eval ->> 'calls'::text)::integer AS eval_calls,
    d.eval ->> 'error'::text AS eval_error,
    o.first_shipped_on,
    o.window_start,
    o.window_end,
    o.loads,
    o.load_sessions,
    o.loaded_turns,
    o.judged_turns,
    o.corrected_turns,
    o.corrected_turns::double precision / NULLIF(o.judged_turns, 0)::double precision AS corrected_rate,
    o.base_judged_turns,
    o.base_corrected_turns,
    o.base_corrected_turns::double precision / NULLIF(o.base_judged_turns, 0)::double precision AS base_corrected_rate,
    o.retired_at,
    o.retired_reason,
    o.measured_at,
    p.project_uuid
   FROM latest_draft d
     FULL JOIN latest_live o ON o.project_id = d.project_id AND o.folder = d.folder
     JOIN projects.projects p ON p.id = COALESCE(d.project_id, o.project_id);

CREATE OR REPLACE VIEW mike.session_steering_v AS
 SELECT i.id AS intervention_id,
    i.session_id,
    s.session_uuid,
    p.project_path,
    st.name AS steerer_name,
    st.display_name AS steerer_display_name,
    v.code AS verdict,
    auth.code AS authority,
    md.code AS mode,
    i.trigger_request_id,
    i.sent_request_id,
    i.sent_response_id,
    i.operator_turn_id,
    i.gate_reason,
    i.off_thread_topic,
    i.confidence,
    i.anchor_text,
    i.verdict_json,
    i.payload_text,
    i.model,
    i.sent_at,
    i.processed_at,
    i.expires_at,
    i.reverted_at,
    i.revert_reason,
    i.created_at,
    p.id AS project_id,
    p.project_uuid
   FROM steering.interventions i
     JOIN sessions.sessions s ON s.id = i.session_id
     JOIN projects.projects p ON p.id = s.project_id
     JOIN steering.steerers st ON st.id = i.steerer_id
     JOIN steering.verdicts v ON v.id = i.verdict_id
     JOIN steering.authorities auth ON auth.id = i.authority_id
     JOIN steering.modes md ON md.id = i.mode_id;

CREATE OR REPLACE VIEW mike.session_summary_v AS
 SELECT s.session_uuid::text AS session_id,
    COALESCE(p.project_path, '(no project)'::text) AS project_path,
    s.first_seen,
    s.last_seen,
    s.last_status,
    s.title,
    s.pinned,
    COALESCE(p.pinned, false) AS project_pinned,
    count(r.id)::integer AS request_count,
    COALESCE(mdl.last_models, ARRAY[]::text[]) AS last_models,
    sq.outcome AS session_outcome,
    sq.quality_score AS session_quality_score,
    sq.judged_at AS session_judged_at,
    s.overview,
    s.overview_generated_at,
        CASE
            WHEN s.project_resolution = 'unresolved'::text OR p.project_path IS NULL OR p.project_path = '(no project)'::text THEN NULL::bigint
            ELSE p.id
        END AS project_id,
    s.cwd,
    s.project_resolution,
        CASE
            WHEN s.project_resolution = 'unresolved'::text OR p.project_path IS NULL OR p.project_path = '(no project)'::text THEN NULL::uuid
            ELSE p.project_uuid
        END AS project_uuid
   FROM sessions.sessions s
     LEFT JOIN projects.projects p ON p.id = s.project_id
     LEFT JOIN requests.requests r ON r.session_id = s.id
     LEFT JOIN LATERAL ( SELECT array_agg(sub.model ORDER BY sub.first_seen) AS last_models
           FROM ( SELECT r2.model,
                    min(r2.created_at) AS first_seen
                   FROM requests.requests r2
                  WHERE r2.session_id = s.id AND r2.model IS NOT NULL
                  GROUP BY r2.model) sub) mdl ON true
     LEFT JOIN mike.session_quality_v sq ON sq.session_id = s.session_uuid::text
  GROUP BY s.id, p.id, mdl.last_models, sq.outcome, sq.quality_score, sq.judged_at;

CREATE OR REPLACE VIEW requests.requests_v AS
 SELECT r.id,
    r.session_id,
    s.session_uuid,
    r.project_id,
    p.project_path,
    m.code AS method,
    r.path,
    r.model,
    r.is_streaming,
    r.message_count,
    r.is_tool_loop,
    st.code AS status,
    tt.code AS turn_type,
    tor.code AS turn_origin,
    r.subagent_persona,
    r.last_user_message,
    r.human_prompt,
    r.params,
    r.request_headers,
    r.intercepted,
    r.correction_request_id,
    r.agent_instance_id,
    r.operator_turn_id,
    r.created_at,
    r.completed_at,
    r.persisted_at,
    p.project_uuid
   FROM requests.requests r
     JOIN sessions.sessions s ON s.id = r.session_id
     JOIN projects.projects p ON p.id = r.project_id
     JOIN requests.methods m ON m.id = r.method_id
     JOIN requests.statuses st ON st.id = r.status_id
     JOIN requests.turn_types tt ON tt.id = r.turn_type_id
     JOIN requests.turn_origins tor ON tor.id = r.turn_origin_id;

CREATE OR REPLACE VIEW steering.verifier_rate_v AS
 SELECT p.project_path,
    count(i.id) FILTER (WHERE ot.judge_failure_reason IS NULL) AS fires_count,
    count(i.id) FILTER (WHERE o.code = 'corrected'::text OR o.code = 'abandoned'::text AND ot.outcome_source = 'frustration_close'::text) AS corrected_count,
    count(i.id) FILTER (WHERE i.delivered_request_id IS NOT NULL AND ot.judge_failure_reason IS NULL) AS delivered_count,
        CASE
            WHEN count(i.id) FILTER (WHERE ot.judge_failure_reason IS NULL) = 0 THEN NULL::double precision
            ELSE round(count(i.id) FILTER (WHERE o.code = 'corrected'::text OR o.code = 'abandoned'::text AND ot.outcome_source = 'frustration_close'::text)::numeric / count(i.id) FILTER (WHERE ot.judge_failure_reason IS NULL)::numeric, 4)::double precision
        END AS corrected_rate,
        CASE
            WHEN count(i.id) FILTER (WHERE ot.judge_failure_reason IS NULL) = 0 THEN NULL::double precision
            ELSE round(count(i.id) FILTER (WHERE i.delivered_request_id IS NOT NULL AND ot.judge_failure_reason IS NULL)::numeric / count(i.id) FILTER (WHERE ot.judge_failure_reason IS NULL)::numeric, 4)::double precision
        END AS delivered_rate,
    count(i.id) FILTER (WHERE ot.judge_failure_reason IS NOT NULL) AS excluded_judge_failed_count,
    p.id AS project_id,
    p.project_uuid
   FROM steering.interventions i
     JOIN sessions.sessions s ON s.id = i.session_id
     JOIN projects.projects p ON p.id = s.project_id
     LEFT JOIN ( SELECT operator_turns.session_id,
            operator_turns.start_request_id,
            operator_turns.end_request_id,
            operator_turns.outcome_id,
            operator_turns.outcome_source,
            operator_turns.judge_failure_reason
           FROM memory.operator_turns
         OFFSET 0) ot ON ot.session_id = i.session_id AND ot.start_request_id <= i.trigger_request_id AND ot.end_request_id >= i.trigger_request_id
     LEFT JOIN memory.turn_outcomes o ON o.id = ot.outcome_id
  WHERE (i.steerer_id IN ( SELECT steerers.id
           FROM steering.steerers
          WHERE steerers.kind = 'verifier'::text))
  GROUP BY p.project_path, p.id, p.project_uuid;

CREATE OR REPLACE VIEW tools.uses_v AS
 SELECT u.id,
    u.wire_tool_use_id,
    u.request_id,
    u.ord,
    u.tool_name,
    u.input,
    u.input ->> 'command'::text AS command,
    u.file_path,
    u.operation,
    u.created_at,
    r.created_at AS request_created_at,
    s.session_uuid,
    p.project_path,
    rb.is_subagent,
    rb.persona_text,
    r.project_id,
    p.project_uuid
   FROM tools.uses u
     JOIN requests.requests r ON r.id = u.request_id
     JOIN sessions.sessions s ON s.id = r.session_id
     JOIN projects.projects p ON p.id = r.project_id
     LEFT JOIN requests.request_bodies_v rb ON rb.request_id = u.request_id;
