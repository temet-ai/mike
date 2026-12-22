SELECT
     s.session_uuid::text AS "session_id!",
     COALESCE(observation.last_status, newest.live_status, s.last_status) AS "last_status?",
     newest.id            AS "newest_request_id?",
     newest.rn            AS "newest_request_number?",
     COALESCE(first_op.user_prompt, first_text.human_prompt) AS "originating_operator_prompt?",
     s.kind               AS "kind?",
     s.launcher           AS "launcher?",
     s.launched_for       AS "launched_for?",
     lc.lifecycle         AS "lifecycle!",
     lc.ended_at          AS "ended_at?",
     lc.ended_reason      AS "ended_reason?"
 FROM sessions.sessions s
 JOIN sessions.session_lifecycle lc ON lc.session_id = s.id
 LEFT JOIN runtime.session_observation_v observation ON observation.session_id = s.id
 LEFT JOIN LATERAL (
     SELECT r.id,
            ROW_NUMBER() OVER (
                PARTITION BY r.session_id
                ORDER BY r.created_at ASC, r.id ASC
            ) AS rn,
            -- Mirrors recover_stale_pending_rows' status-to-string mapping —
            -- keep the two in sync.
            CASE st.code
                WHEN 'pending'   THEN 'Pending'
                WHEN 'streaming' THEN 'Streaming'
                WHEN 'complete'  THEN 'Complete'
                WHEN 'error'     THEN 'Error: ' || COALESCE(re.message, '')
            END AS live_status
     FROM requests.requests r
     JOIN requests.statuses st ON st.id = r.status_id
     LEFT JOIN requests.errors re ON re.request_id = r.id
     WHERE r.session_id = $1
     ORDER BY r.created_at DESC, r.id DESC
     LIMIT 1
 ) newest ON TRUE
 LEFT JOIN LATERAL (
     -- A session is named after its first prompt, a person's or its
     -- launcher's: one lookup per kind on idx_pk_classifications_session_kind.
     -- The `+ 0` is needed: a bare min() or an ORDER BY ... LIMIT 1 on
     -- request_id lets the planner walk the whole table in request order
     -- for a session with many rows.
     SELECT COALESCE(ot.user_prompt, sr.human_prompt) AS user_prompt
       FROM (
           SELECT min(of_kind.request_id) AS request_id
             FROM prompt_kinds.kinds pk_kinds
            CROSS JOIN LATERAL (
                SELECT min(pk_cls.request_id + 0) AS request_id
                  FROM prompt_kinds.classifications pk_cls
                 WHERE pk_cls.session_id = $1
                   AND pk_cls.kind_id = pk_kinds.id
            ) of_kind
            WHERE pk_kinds.code IN ('operator', 'launcher-prompt')
       ) first_cls
       JOIN memory.operator_turns ot ON ot.start_request_id = first_cls.request_id
       LEFT JOIN requests.requests sr ON sr.id = first_cls.request_id
 ) first_op ON TRUE
 LEFT JOIN LATERAL (
     -- Fallback title for a session branch 1 cannot reach: a dispatched
     -- subagent, a spawned peer, or a hook-driven session gets no operator
     -- prompt to classify. Uses the session's own earliest human-authored
     -- prompt, excluding sidecar and probe origins.
     --
     -- `first_op.user_prompt IS NULL` is a required performance guard, not
     -- cosmetic — it keeps this scan off every session branch 1 already
     -- answered. Ordering on (created_at, id) matches
     -- idx_requests_session_created_id so the scan stops at the first
     -- match instead of reading the whole session and sorting.
     --
     -- The `NOT EXISTS` fires the fallback only for a row the classifier
     -- never touched. Without it, a turn classified as something other
     -- than 'operator' would still fall through to its own human_prompt,
     -- when the contract requires NULL here instead.
     SELECT r_any.human_prompt
       FROM requests.requests r_any
      WHERE first_op.user_prompt IS NULL
        AND r_any.session_id = $1
        AND r_any.human_prompt IS NOT NULL
        AND r_any.human_prompt <> ''
        AND NOT EXISTS (
            SELECT 1 FROM prompt_kinds.classifications pk_any
             WHERE pk_any.request_id = r_any.id
        )
        AND r_any.turn_origin_id IN (
            SELECT id FROM requests.turn_origins
             WHERE code IN (
                 'primary', 'primary_first', 'subagent', 'workflow_subagent'
             )
        )
      ORDER BY r_any.created_at ASC, r_any.id ASC
      LIMIT 1
 ) first_text ON TRUE
 WHERE s.id = $1
