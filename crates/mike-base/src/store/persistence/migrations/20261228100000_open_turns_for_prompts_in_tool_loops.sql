-- Operator turns for prompts the operator typed into a running tool loop (temet-ai/mike#574).
-- Before #574 a main-lane tool-loop request opened no turn, so a prompt typed after
-- "[Request interrupted by user", sent mid-turn ("The user sent a new message while you were
-- working:") or carried under a new x-claude-code-prompt-id got no turn when none was open, and
-- the turn judge, the harvester and the supply-verdict pass never saw it.
-- For each such request of the last 14 days with no turn (main lane, no agent id, author
-- operator, turn type tool_loop, and either marker or a prompt id differing from the previous
-- main-lane request's), this opens a closed operator turn spanning to the last turnless request
-- before the next turn start or the next such request. 20261228100001 stamps the span's
-- requests and 20261228100002 counts the turns. A turn is closed at its last request's
-- completion but created now, so the dossier backstop, which reads turns created in the last
-- 48 hours, writes its turn facts and the judges and the supply-verdict pass can take it up.
-- On the capture database on 10 Dec 2026,
-- counted read-only: 110 requests in 68 sessions. Running it again opens nothing.
SET LOCAL lock_timeout = '5s';
SET LOCAL jit = off;

WITH turnless AS MATERIALIZED (
    SELECT r.id, r.session_id, r.project_id, r.created_at, r.human_prompt, r.subagent_persona,
           r.claude_code_prompt_id AS prompt_id
      FROM requests.requests r
      JOIN requests.turn_origins o ON o.id = r.turn_origin_id AND o.code IN ('primary', 'primary_first')
      JOIN requests.turn_types tt ON tt.id = r.turn_type_id AND tt.code = 'tool_loop'
      JOIN requests.author_kinds ak ON ak.id = r.author_kind_id AND ak.code = 'operator'
     WHERE r.created_at > now() - interval '14 days'
       AND r.operator_turn_id IS NULL
       AND r.claude_code_agent_id IS NULL
), candidates AS MATERIALIZED (
    SELECT t.*
      FROM turnless t
      LEFT JOIN LATERAL (
          SELECT p.claude_code_prompt_id
            FROM requests.requests p
            JOIN requests.turn_origins po
              ON po.id = p.turn_origin_id AND po.code IN ('primary', 'primary_first')
           WHERE p.session_id = t.session_id
             AND p.created_at <= t.created_at
             AND p.id < t.id
             AND p.claude_code_agent_id IS NULL
           ORDER BY p.created_at DESC, p.id DESC
           LIMIT 1
      ) prev ON true
     WHERE ltrim(t.human_prompt) LIKE '[Request interrupted by user%'
        OR ltrim(t.human_prompt) LIKE 'The user sent a new message while you were working:%'
        OR (t.prompt_id IS NOT NULL AND t.prompt_id IS DISTINCT FROM prev.claude_code_prompt_id)
), bounded AS (
    SELECT c.*,
           LEAST(next_turn.start_request_id,
                 lead(c.id) OVER (PARTITION BY c.session_id ORDER BY c.id)) AS next_boundary
      FROM candidates c
      LEFT JOIN LATERAL (
          SELECT t.start_request_id
            FROM memory.operator_turns t
           WHERE t.session_id = c.session_id
             AND t.start_request_id > c.id
           ORDER BY t.start_request_id
           LIMIT 1
      ) next_turn ON true
), spans AS (
    SELECT b.*, last.id AS end_request_id,
           coalesce(last.completed_at, last.created_at) AS ended_at
      FROM bounded b
     CROSS JOIN LATERAL (
         SELECT r.id, r.completed_at, r.created_at
           FROM requests.requests r
          WHERE r.session_id = b.session_id
            AND r.id >= b.id
            AND (b.next_boundary IS NULL OR r.id < b.next_boundary)
            AND r.operator_turn_id IS NULL
          ORDER BY r.id DESC
          LIMIT 1
     ) last
)
INSERT INTO memory.operator_turns (
    session_id, project_id,
    start_request_id, end_request_id,
    user_prompt, opened_by,
    subject_command, subject_agent,
    closed_at, classified_at,
    outcome_evidence_request_id
)
SELECT s.session_id, s.project_id,
       s.id, s.end_request_id,
       s.human_prompt, 'operator',
       NULLIF(substring(s.human_prompt FROM '^\s*(/[A-Za-z0-9][A-Za-z0-9_:-]*)'), ''),
       coalesce(s.subagent_persona, 'main'),
       s.ended_at, s.ended_at,
       s.next_boundary
  FROM spans s
 WHERE NOT EXISTS (
     SELECT 1 FROM memory.operator_turns t WHERE t.start_request_id = s.id
 );
