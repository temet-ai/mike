WITH stops AS MATERIALIZED (
    SELECT r.id, r.created_at, r.session_id, r.question_set, r.state, r.answers, s.session_uuid, f.run_id
      FROM decisions.records r
      JOIN launch.fleets f     ON f.id = r.fleet_run_id
      JOIN sessions.sessions s ON s.id = r.session_id
     WHERE r.point = 'fleet_stop_check'
       AND r.mode = 'on'
       AND r.created_at >= $1
       AND r.state <> '{}'::jsonb
       AND f.run_id IS NOT NULL
)
SELECT st.id,
       st.created_at AS stopped_at,
       st.session_id,
       st.run_id,
       st.question_set AS variant,
       st.state,
       st.answers,
       act.id AS report_id,
       act.occurred_at AS reported_at,
       EXISTS (SELECT 1
                 FROM agents.work_items w
                WHERE w.session_id = st.session_id
                  AND w.launched_at < st.created_at
                  AND (w.finished_at IS NULL OR w.finished_at > st.created_at)) AS own_work_open,
       EXISTS (SELECT 1
                 FROM launch.tree_checks t
                WHERE split_part(t.run_id, '#', 1) = st.run_id
                  AND t.started_at <= act.occurred_at
                  AND (t.finished_at IS NULL OR t.finished_at > st.created_at)) AS a_check_ran,
       EXISTS (SELECT 1
                 FROM launch.tree_changes c
                WHERE c.run_id = st.run_id
                  AND c.seen_at > st.created_at
                  AND c.seen_at <= act.occurred_at) AS files_changed,
       EXISTS (SELECT 1
                 FROM workspace.questions q
                WHERE q.asker_session_id = st.session_id
                  AND q.created_at < st.created_at
                  AND q.settled_at > st.created_at
                  AND q.settled_at <= act.occurred_at) AS answer_came,
       still.question_uuid AS question_left_open,
       EXISTS (SELECT 1
                 FROM mailbox.messages m
                 JOIN mailbox.messages a ON a.in_reply_to_id = m.id
                WHERE m.from_session_id = st.session_id
                  AND a.to_session_id = st.session_id
                  AND m.queued_at < st.created_at
                  AND a.queued_at > st.created_at
                  AND a.queued_at <= act.occurred_at) AS reply_came
  FROM stops st
 CROSS JOIN LATERAL (
        SELECT e.id, e.kind, e.occurred_at
          FROM launch.fleet_events e
         WHERE e.session_uuid = st.session_uuid
           AND e.run_id = st.run_id
           AND e.kind IN ('report_filed', 'commit_landed', 'question_asked')
           AND e.occurred_at > st.created_at
         ORDER BY e.occurred_at, e.id
         LIMIT 1
       ) act
  LEFT JOIN LATERAL (
        SELECT q.question_uuid
          FROM workspace.questions q
         WHERE q.asker_session_id = st.session_id
           AND q.created_at < st.created_at
           AND (q.settled_at IS NULL OR q.settled_at > act.occurred_at)
         ORDER BY q.created_at DESC, q.id DESC
         LIMIT 1
       ) still ON true
 WHERE act.kind = 'report_filed'
 ORDER BY st.id
