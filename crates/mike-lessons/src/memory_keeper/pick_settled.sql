WITH calls AS MATERIALIZED (
    -- Reads and checkpoints of the main chat that came back without an error. The result is the receipt.
    SELECT q.operator_turn_id AS turn_id, u.id AS use_id, u.wire_tool_use_id, u.created_at AS used_at,
           r.created_at AS known_at,
           regexp_replace(u.tool_name, '^.*__', '') AS tool, u.input ->> 'slug' AS slug
      FROM tools.uses u
      JOIN requests.requests q ON q.id = u.request_id
      JOIN tools.results r ON r.tool_use_id = u.id AND NOT r.is_error
     WHERE u.tool_name IN ('mcp__tether__work_thread_get', 'mcp__tether__work_thread_checkpoint',
                           'mcp__mike__work_thread_get', 'mcp__mike__work_thread_checkpoint')
       AND u.created_at >= $1
       AND q.operator_turn_id IS NOT NULL
       AND q.claude_code_agent_id IS NULL
       AND COALESCE(u.input ->> 'slug', '') <> ''
), asked AS MATERIALIZED (
    SELECT r.id, r.created_at, r.session_id, r.state, r.questions, r.answers,
           right(btrim(r.state ->> 'operator_message'), 200) AS ending,
           EXISTS (SELECT 1
                     FROM jsonb_array_elements(r.state -> 'candidate_threads') c
                    WHERE strpos(lower(r.state ->> 'operator_message'), lower(c ->> 'slug')) > 0
                  ) AS holds_a_name
      FROM decisions.records r
     WHERE r.point = 'thread_pick'
       AND r.mode IN ('on', 'shadow')
       AND r.question_set = $2
       AND r.created_at >= $1
), turns AS MATERIALIZED (
    SELECT t.id, t.session_id, t.project_id, t.created_at, t.opened_by,
           right(btrim(t.user_prompt), 200) AS ending
      FROM memory.operator_turns t
     WHERE t.id IN (SELECT turn_id FROM calls)
    UNION
    SELECT t.id, t.session_id, t.project_id, t.created_at, t.opened_by,
           right(btrim(t.user_prompt), 200)
      FROM asked a
      JOIN memory.operator_turns t
        ON t.created_at BETWEEN a.created_at - interval '2 minutes'
                            AND a.created_at + interval '2 minutes'
     WHERE a.holds_a_name AND right(btrim(t.user_prompt), 200) = a.ending
), pairs AS (
    SELECT a.id AS record_id, t.id AS turn_id,
           row_number() OVER (PARTITION BY a.id
                              ORDER BY abs(extract(epoch FROM t.created_at - a.created_at)), t.id) AS nth_turn,
           row_number() OVER (PARTITION BY t.id
                              ORDER BY abs(extract(epoch FROM t.created_at - a.created_at)), a.id) AS nth_ask,
           count(*) OVER (PARTITION BY a.id) AS turns
      FROM asked a
      JOIN turns t ON t.created_at BETWEEN a.created_at - interval '2 minutes'
                                       AND a.created_at + interval '2 minutes'
                  AND t.ending = a.ending
                  AND (a.session_id IS NULL OR a.session_id = t.session_id)
), linked AS MATERIALIZED (
    SELECT a.*, t.id AS turn_id, t.session_id AS asker, t.project_id, t.opened_by, s.session_uuid
      FROM pairs p
      JOIN asked a ON a.id = p.record_id
      JOIN turns t ON t.id = p.turn_id
      JOIN sessions.sessions s ON s.id = t.session_id
     WHERE p.nth_turn = 1 AND p.nth_ask = 1 AND p.turns = 1
), confirmed AS MATERIALIZED (
    -- What the session did with a thread of its project after the question was asked. A checkpoint counts
    -- when the thread's own history has it from this session.
    SELECT l.id AS record_id, c.use_id, c.wire_tool_use_id, c.used_at, c.known_at, c.tool, c.slug,
           w.id AS thread_id, w.created_at AS thread_created_at
      FROM linked l
      JOIN calls c ON c.turn_id = l.turn_id AND c.used_at >= l.created_at
      JOIN work.threads w ON w.project_id = l.project_id AND w.slug = c.slug
     WHERE c.tool = 'work_thread_get'
        OR EXISTS (SELECT 1 FROM work.thread_log g
                    WHERE g.thread_id = w.id AND g.session_uuid = l.session_uuid
                      AND g.kind = 'checkpoint'
                      AND g.created_at BETWEEN c.used_at - interval '5 seconds'
                                           AND c.known_at + interval '5 seconds')
), kept_up AS (
    SELECT c.record_id, count(DISTINCT c.thread_id) AS threads
      FROM confirmed c
     WHERE c.tool = 'work_thread_checkpoint'
     GROUP BY c.record_id
), settling AS (
    -- The thread whose state the session replaced is the one the turn worked on, when there is only one.
    -- Otherwise the first call says which thread the session turned to.
    SELECT DISTINCT ON (c.record_id) c.*, COALESCE(k.threads, 0) AS checkpointed
      FROM confirmed c
      LEFT JOIN kept_up k ON k.record_id = c.record_id
     ORDER BY c.record_id, (k.threads = 1 AND c.tool = 'work_thread_checkpoint') IS TRUE DESC, c.use_id
), offered AS (
    SELECT l.id AS record_id, w.id AS thread_id, c ->> 'slug' AS slug,
           EXISTS (SELECT 1 FROM work.thread_sessions x
                    WHERE x.thread_id = w.id AND x.session_uuid = l.session_uuid
                      AND x.first_seen_at < l.created_at) AS is_linked,
           wrote.wrote_at
      FROM linked l
      CROSS JOIN LATERAL jsonb_array_elements(l.state -> 'candidate_threads') c
      LEFT JOIN work.threads w ON w.project_id = l.project_id AND w.slug = c ->> 'slug'
      LEFT JOIN LATERAL (
           SELECT max(e.created_at) AS wrote_at
             FROM work.thread_log e
            WHERE e.thread_id = w.id AND e.session_uuid = l.session_uuid
              AND e.created_at < l.created_at) wrote ON true
), ties AS (
    SELECT o.record_id,
           jsonb_object_agg(o.slug, jsonb_build_object(
               'linked', o.is_linked OR o.wrote_at IS NOT NULL,
               'latest', COALESCE(o.wrote_at = o.newest, false)))
               FILTER (WHERE o.thread_id IS NOT NULL) AS ties,
           array_agg(DISTINCT o.thread_id) AS threads
      FROM (SELECT o.*, max(o.wrote_at) OVER (PARTITION BY o.record_id) AS newest FROM offered o) o
     GROUP BY o.record_id
)
SELECT l.id AS record_id, l.created_at AS decided_at, l.state, l.questions, l.answers,
       l.asker AS session_id, l.session_uuid, decisions.learning_group(l.asker) AS family,
       l.turn_id,
       CASE WHEN sessions.a_program_drives(l.asker) THEN 'machine' ELSE l.opened_by END AS opened_by,
       COALESCE(k.ties, '{}'::jsonb) AS ties,
       -- The threads on offer, whose titles and goals are among the facts. An empty place: that thread is gone.
       COALESCE(k.threads, '{}') AS threads,
       c.tool, c.checkpointed, c.slug AS used_slug, c.known_at, c.wire_tool_use_id AS use_id, c.use_id AS use_row,
       earlier.turns AS earlier_turns,
       c.thread_created_at,
       EXISTS (SELECT 1 FROM memory.keeper_supplies ks
                WHERE ks.session_uuid = l.session_uuid AND ks.thread_id = c.thread_id
                  AND ks.block_hash IS NOT NULL AND ks.created_at < c.used_at) AS had_its_card
  FROM linked l
  LEFT JOIN settling c ON c.record_id = l.id
 -- The operator's last messages are among the facts. mike reads at most four.
 CROSS JOIN LATERAL (
       SELECT coalesce(array_agg(before.id ORDER BY before.id), '{}') AS turns
         FROM (SELECT t.id FROM memory.operator_turns t
                WHERE t.session_id = l.asker AND t.id < l.turn_id
                ORDER BY t.id DESC LIMIT 4) before) earlier
  LEFT JOIN ties k ON k.record_id = l.id
 ORDER BY l.id
