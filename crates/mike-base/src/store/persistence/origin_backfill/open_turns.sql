-- Opens the planned turns, dated when their prompts were typed. settle_turns.sql sets where they end.
INSERT INTO memory.operator_turns (
    session_id, project_id, start_request_id, end_request_id,
    user_prompt, opened_by, subject_command, subject_agent,
    created_at, closed_at, classified_at, outcome_evidence_request_id
)
SELECT r.session_id, r.project_id, r.id, r.id,
       r.human_prompt, p.opened_by,
       nullif(substring(r.human_prompt FROM '^\s*(/[A-Za-z0-9][A-Za-z0-9_:-]*)'), ''),
       'main',
       r.created_at, r.created_at, r.created_at, p.next_start_id
  FROM unnest($1::bigint[], $2::text[], $3::bigint[]) AS p(request_id, opened_by, next_start_id)
  JOIN requests.requests r ON r.id = p.request_id
RETURNING id AS "turn_id!", start_request_id AS "request_id!"
