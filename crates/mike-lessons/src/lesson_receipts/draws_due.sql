-- The draws of both groups whose window can be read: the turn of the request the decision was made for,
-- and the machine turns after it. That request is the one decisions.attempt_requests names, linked when it
-- was captured, and never one found by time. Neither rule looks at whether the lesson arrived. A draw is
-- read again every six hours for two weeks, until its later requests are known. A lesson whose revision
-- was not kept was seen as it is only if it was never changed.
-- delivered: this very draw put the lesson into a request that completed. reached_otherwise: the same words
-- got to the same agent through another decision; not known when a supply does not say which words or whose.
WITH waiting AS MATERIALIZED (
    SELECT d.id, d.attempt_id, d.lesson_id, d.session_id, d.lesson_revision, d.chance, d.drawn, d.drawn_at
      FROM decisions.lesson_draws d
      LEFT JOIN decisions.lesson_draw_outcomes known ON known.draw_id = d.id
     WHERE d.stage <> 'legacy'
       AND d.drawn_at < $2::timestamptz
       AND (known.draw_id IS NULL
            OR (known.later_requests IS NULL
                AND coalesce(known.censored, '') NOT IN ('text_changed', 'nothing_to_check')
                AND known.checked_at < $2::timestamptz - interval '6 hours'
                AND d.drawn_at > $2::timestamptz - interval '14 days'))
),
opened AS (
    SELECT w.*, q.id AS request_id, q.operator_turn_id AS turn_id, q.created_at AS began_at,
           q.claude_code_agent_id AS agent
      FROM waiting w
      LEFT JOIN decisions.attempt_requests asked_for ON asked_for.attempt_id = w.attempt_id
      LEFT JOIN requests.requests q ON q.id = asked_for.request_id AND q.session_id = w.session_id
),
windows AS (
    SELECT o.*, array_append(coalesce(f.reply_window_segment_ids, '{}'), o.turn_id) AS turns,
           greatest(ot.closed_at, segments.closed_at) AS closed_at,
           coalesce(ot.closed_at IS NOT NULL AND f.next_state <> 'pending' AND segments.open = 0
               AND greatest(ot.closed_at, segments.closed_at) < $2::timestamptz, false) AS closed
      FROM opened o
      LEFT JOIN memory.operator_turns ot ON ot.id = o.turn_id
      LEFT JOIN memory.turn_facts f ON f.operator_turn_id = o.turn_id
     CROSS JOIN LATERAL (
           SELECT count(*) FILTER (WHERE st.closed_at IS NULL) AS open, max(st.closed_at) AS closed_at
             FROM memory.operator_turns st
            WHERE st.id = ANY (f.reply_window_segment_ids)) segments
),
due AS (
    SELECT w.* FROM windows w
     WHERE w.closed OR w.request_id IS NULL
        OR w.drawn_at < $2::timestamptz - interval '14 days'
     ORDER BY w.drawn_at DESC, w.id DESC
     LIMIT $1::bigint
)
SELECT d.id AS draw_id, d.session_id, d.request_id, d.agent, d.began_at, d.closed, d.closed_at,
       array_remove(d.turns, NULL) AS turns,
       CASE WHEN l.revision = coalesce(d.lesson_revision, 1) THEN l.text END AS text,
       coalesce(answered.unfinished, 0) AS unfinished,
       CASE WHEN d.request_id IS NULL THEN NULL
            WHEN NOT d.drawn THEN false
            WHEN arrived.by_this_draw THEN true
            WHEN arrived.maybe_by_this_draw IS NOT TRUE THEN false END AS delivered,
       CASE WHEN arrived.otherwise THEN true
            WHEN d.request_id IS NOT NULL AND arrived.unclear IS NOT TRUE AND answered.unfinished = 0
            THEN false END AS reached_otherwise,
       arrived.later AS reached_later,
       CASE WHEN ended.at IS NOT NULL OR quiet.long THEN coalesce(ended.at, $2::timestamptz) END AS until,
       later.requests AS later_requests
  FROM due d
  JOIN memory.lessons l ON l.id = d.lesson_id
  LEFT JOIN LATERAL (
       SELECT count(*) FILTER (WHERE st.code <> 'complete') AS unfinished
         FROM requests.requests q
         JOIN requests.statuses st ON st.id = q.status_id
         JOIN requests.turn_origins origin ON origin.id = q.turn_origin_id
        WHERE q.operator_turn_id = ANY (d.turns) AND q.id >= d.request_id
          AND origin.code IN ('primary', 'primary_first', 'subagent', 'workflow_subagent')) answered ON true
  LEFT JOIN LATERAL (
       SELECT min(c.began_at) AS at
         FROM state.session_contexts c
        WHERE c.session_id = d.session_id AND c.began_at > d.began_at) ended ON true
  LEFT JOIN LATERAL (
       SELECT s.last_active_at < $2::timestamptz - interval '1 day' AS long
         FROM sessions.session_lifecycle s
        WHERE s.session_id = d.session_id) quiet ON true
  LEFT JOIN LATERAL (
       SELECT bool_or(got.in_window AND got.complete AND got.of_this_draw AND got.same_words) AS by_this_draw,
              bool_or(got.in_window AND got.of_this_draw) AS maybe_by_this_draw,
              bool_or(got.in_window AND got.complete AND NOT got.of_this_draw AND got.same_words) AS otherwise,
              bool_or(got.in_window AND got.same_words IS NOT TRUE) AS unclear,
              bool_or(NOT got.in_window AND got.complete AND got.same_words
                      AND got.at < coalesce(ended.at, $2::timestamptz)) AS later
         FROM (SELECT coalesce(q.operator_turn_id = ANY (d.turns), false) AS in_window,
                      st.code = 'complete' AS complete, q.created_at AS at,
                      i.decision_attempt IS NOT DISTINCT FROM d.attempt_id AS of_this_draw,
                      i.lesson_revision = coalesce(d.lesson_revision, 1)
                          AND (i.decision_known
                               OR (i.decision_attempt IS NULL AND i.chance = 1)) AS same_words
                 FROM memory.supplied_items i
                 JOIN requests.requests q ON q.id = i.request_id
                 JOIN requests.statuses st ON st.id = q.status_id
                WHERE i.session_id = d.session_id AND i.lesson_id = d.lesson_id AND i.route <> 'standing'
                  AND q.id >= d.request_id
                  AND q.claude_code_agent_id IS NOT DISTINCT FROM d.agent) got) arrived ON true
  LEFT JOIN LATERAL (
       SELECT count(*)::integer AS requests
         FROM requests.requests q
         JOIN requests.turn_origins origin ON origin.id = q.turn_origin_id
        WHERE (ended.at IS NOT NULL OR quiet.long)
          AND q.session_id = d.session_id AND q.id > d.request_id
          AND origin.code IN ('primary', 'primary_first')
          AND q.created_at < coalesce(ended.at, $2::timestamptz)
          AND NOT q.operator_turn_id = ANY (d.turns)) later ON ended.at IS NOT NULL OR quiet.long
