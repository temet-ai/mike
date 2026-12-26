WITH stops AS MATERIALIZED (
    SELECT r.id, NULL::text AS item, r.created_at, r.session_id, r.question_set, r.state, r.answers, r.applied,
           s.session_uuid, f.run_id
      FROM decisions.records r
      JOIN launch.fleets f     ON f.id = r.fleet_run_id
      JOIN sessions.sessions s ON s.id = r.session_id
     WHERE r.point = 'fleet_stop_check'
       AND r.mode = 'on'
       AND r.created_at >= $1
       AND r.state <> '{}'::jsonb
       AND f.run_id IS NOT NULL
     UNION ALL
    SELECT NULL, o.subject_key, o.first_asked_at, o.session_id, o.variant, n.state, NULL, 'let_through',
           s.session_uuid, f.run_id
      FROM decisions.opportunities o
      JOIN decisions.snapshots n ON n.opportunity_id = o.id
      JOIN launch.fleets f       ON f.id = o.fleet_run_id
      JOIN sessions.sessions s   ON s.id = o.session_id
     WHERE o.point = 'fleet_stop_check'
       AND o.mode = 'on'
       AND o.eligibility = 'settled_by_rule'
       AND o.reason = 'own_agent_running'
       AND o.first_asked_at >= $1
       AND n.state <> '{}'::jsonb
       AND f.run_id IS NOT NULL
)
SELECT st.id AS "id?",
       st.item AS "item_of_the_rule?",
       st.created_at AS "stopped_at!",
       st.session_id AS "session_id!",
       st.run_id AS "run_id!",
       st.question_set AS "variant!",
       st.state AS "state!",
       st.answers,
       (st.applied = 'pushed_back') IS TRUE AS "pushed_back!",
       asked.uuids AS "asked: Vec<uuid::Uuid>",
       waiting.question_uuid AS "open_question?",
       waiting.settled_at AS "answered_at?",
       reply.id AS "reply_id?",
       reply.queued_at AS "replied_at?",
       unread.sent AS "open_mail!",
       act.id AS "act_id?",
       act.occurred_at AS "acted_at?",
       heard.at AS "heard_at?",
       own.id AS "own_work_id?",
       own.kind AS "own_work_kind?",
       own.finished_at AS "own_work_ended_at?",
       EXISTS (SELECT 1
                 FROM agents.work_items w
                WHERE w.session_id = st.session_id
                  AND w.launched_at < st.created_at
                  AND (w.finished_at IS NULL OR w.finished_at > st.created_at)) AS "own_work_open!"
  FROM stops st
  LEFT JOIN LATERAL (
        SELECT array_agg(q.question_uuid ORDER BY q.settled_at) AS uuids
          FROM workspace.questions q
         WHERE q.asker_session_id = st.session_id
           AND q.settled_at <= st.created_at
       ) asked ON true
  LEFT JOIN LATERAL (
        SELECT q.question_uuid, q.settled_at
          FROM workspace.questions q
         WHERE q.asker_session_id = st.session_id
           AND q.blocked
           AND q.created_at < st.created_at
           AND q.settled_at > st.created_at
           AND q.settled_by_session_id <> q.asker_session_id
         ORDER BY q.settled_at
         LIMIT 1
       ) waiting ON true
  LEFT JOIN LATERAL (
        SELECT a.message_uuid AS id, a.queued_at
          FROM mailbox.messages m
          JOIN mailbox.messages a ON a.in_reply_to_id = m.id
                                 AND a.to_session_id = m.from_session_id
         WHERE m.from_session_id = st.session_id
           AND m.queued_at < st.created_at
           AND a.queued_at > st.created_at
         ORDER BY a.queued_at
         LIMIT 1
       ) reply ON true
  LEFT JOIN LATERAL (
        SELECT (SELECT count(*)
                  FROM workspace.questions q
                 WHERE q.asker_session_id = st.session_id
                   AND q.created_at < st.created_at
                   AND (q.settled_at IS NULL OR q.settled_at > st.created_at))
             + (SELECT count(*)
                  FROM mailbox.messages m
                 WHERE m.from_session_id = st.session_id
                   AND m.queued_at < st.created_at
                   AND NOT EXISTS (
                         SELECT 1 FROM mailbox.messages a
                          WHERE a.from_session_id = m.to_session_id
                            AND a.to_session_id = m.from_session_id
                            AND a.queued_at > m.queued_at
                            AND a.queued_at <= st.created_at)) AS sent
       ) unread ON true
  LEFT JOIN LATERAL (
        SELECT e.id, e.occurred_at
          FROM launch.fleet_events e
         WHERE e.session_uuid = st.session_uuid
           AND e.run_id = st.run_id
           AND e.kind IN ('report_filed', 'commit_landed', 'question_asked')
           AND e.occurred_at > st.created_at
         ORDER BY e.occurred_at
         LIMIT 1
       ) act ON true
  LEFT JOIN LATERAL (
        SELECT min(m.queued_at) AS at
          FROM mailbox.messages m
         WHERE m.to_session_id = st.session_id
           AND m.queued_at > st.created_at
       ) heard ON true
  LEFT JOIN LATERAL (
        SELECT q.id
          FROM requests.requests q
         WHERE q.session_id = st.session_id
           AND q.claude_code_agent_id IS NULL
           AND q.turn_origin_id IN (1, 6)
           AND q.created_at > st.created_at
         ORDER BY q.created_at, q.id
         LIMIT 1
       ) next ON true
  LEFT JOIN LATERAL (
        SELECT w.id, w.kind, w.finished_at
          FROM agents.work_items w
         WHERE w.session_id = st.session_id
           AND w.owner_agent_id IS NULL
           AND w.launched_at < st.created_at
           AND w.finished_at > st.created_at
           AND w.finished_request_id = next.id
         ORDER BY w.kind = 'agent' DESC, w.finished_at, w.id
         LIMIT 1
       ) own ON true
 ORDER BY st.created_at, st.id
