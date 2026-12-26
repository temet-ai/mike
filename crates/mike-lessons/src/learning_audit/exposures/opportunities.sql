WITH RECURSIVE asked AS MATERIALIZED (
    SELECT r.id AS record_id, r.created_at, r.session_id, nullif(r.request_id, 0) AS request_id,
           r.composed -> 'verdict' AS verdict
      FROM decisions.records r
     WHERE r.point = 'lesson_supply'
       AND r.mode = 'on'
       AND r.outcome = 'ok'
       AND r.applied IN ('sent', 'held')
       AND r.session_id IS NOT NULL
       AND r.created_at >= $1 AND r.created_at < $2
       AND jsonb_typeof(r.composed #> '{verdict,situations}') = 'array'
),
came_up AS MATERIALIZED (
    SELECT a.record_id, a.created_at, a.session_id, a.request_id,
           (s.pair ->> 0)::bigint AS lesson_id,
           CASE WHEN a.verdict -> 'let_through' @> (s.pair -> 0) THEN 'let_through'
                WHEN a.verdict -> 'keep' @> (s.pair -> 0) THEN 'keep'
                WHEN a.verdict -> 'hold' @> (s.pair -> 0) THEN 'hold' END AS decision
      FROM asked a
      CROSS JOIN LATERAL jsonb_array_elements(a.verdict -> 'situations') s(pair)
     WHERE (s.pair ->> 1)::float8 >= (a.verdict ->> 'comes_up_at')::float8
),
ancestors AS (
    SELECT DISTINCT c.session_id, c.session_id AS ancestor_id, 0 AS steps
      FROM came_up c
    UNION ALL
    SELECT a.session_id, s.parent_session_id, a.steps + 1
      FROM ancestors a
      JOIN sessions.sessions s ON s.id = a.ancestor_id
     WHERE s.parent_session_id IS NOT NULL AND a.steps < 32
),
families AS (
    SELECT DISTINCT ON (session_id) session_id, ancestor_id AS family_id
      FROM ancestors
     ORDER BY session_id, steps DESC
)
SELECT f.family_id, c.record_id, c.lesson_id, c.decision,
       md5(r.state -> 'lessons' -> c.lesson_id::text ->> 'text') AS revision,
       coalesce(target.project_path, p.project_path) AS project,
       opening.model,
       t.id AS turn_id,
       coalesce(t.opened_by = 'operator', false) AS opened_by_operator,
       coalesce(given.supplied_at < coalesce(t.closed_at, 'infinity'), false) AS given_in_time,
       EXISTS (
           SELECT 1 FROM memory.supplied_items other
            WHERE other.session_id = c.session_id
              AND other.lesson_id = c.lesson_id
              AND other.item_kind = 'lesson'
              AND other.supplied_at < $2
              AND (other.route = 'standing' OR other.supplied_at < c.created_at)) AS already_there,
       CASE WHEN use_verdict.hand_checked_at < $2 THEN use_verdict.hand_verdict
            WHEN use_verdict.judged_at < $2 THEN use_verdict.verdict END AS use_verdict,
       coalesce(use_verdict.judged_at < $2
                AND decisions.verdict_writer(
                    use_verdict.model, coalesce(use_verdict.hand_checked_at < $2, false)) = 'our_model',
                false) AS use_verdict_is_ours,
       CASE WHEN t.outcome_projected_at < $2 THEN t.reaction END AS reaction,
       coalesce(decisions.verdict_writer(coalesce(judged.corrected_by, judged.model), false) = 'our_model'
                AND judged.reaction IS NOT DISTINCT FROM t.reaction, false) AS reaction_is_ours,
       coalesce(judged.id IS NOT NULL
                AND judged.next_genuine_request_id IS DISTINCT FROM facts.next_genuine_request_id,
                false) AS reaction_is_stale,
       last_check.exit_code AS check_after_last_change,
       facts.checks_failed::bigint AS checks_failed,
       CASE WHEN t.closed_at < $2 THEN t.tool_error_count END AS tool_errors,
       CASE WHEN t.closed_at < $2 THEN t.tool_call_count END AS tool_calls,
       CASE WHEN t.closed_at < $2 THEN t.total_output_tokens END AS output_tokens
  FROM came_up c
  JOIN families f ON f.session_id = c.session_id
  JOIN decisions.records r ON r.id = c.record_id
  LEFT JOIN requests.requests asking ON asking.id = c.request_id
  LEFT JOIN LATERAL (
       SELECT n.id
         FROM memory.operator_turns n
        WHERE asking.operator_turn_id IS NULL
          AND n.session_id = c.session_id
          AND n.created_at >= c.created_at - interval '5 seconds'
          AND n.created_at < c.created_at + interval '5 minutes'
          AND n.created_at < $2
        ORDER BY n.created_at, n.id
        LIMIT 1) opened ON true
  LEFT JOIN memory.operator_turns t ON t.id = coalesce(asking.operator_turn_id, opened.id)
  LEFT JOIN requests.requests opening ON opening.id = t.start_request_id
  LEFT JOIN projects.projects p ON p.id = t.project_id
  LEFT JOIN projects.projects target ON target.id = p.merged_into_id
  LEFT JOIN memory.turn_facts facts ON facts.operator_turn_id = t.id AND facts.built_at < $2
  LEFT JOIN memory.turn_verdicts judged
         ON judged.id = t.live_verdict_id AND t.outcome_projected_at < $2
  LEFT JOIN LATERAL (
       SELECT i.id, i.supplied_at
         FROM memory.supplied_items i
        WHERE i.session_id = c.session_id
          AND i.lesson_id = c.lesson_id
          AND i.item_kind = 'lesson'
          AND i.route <> 'standing'
          AND i.supplied_at >= c.created_at
          AND i.supplied_at < $2
        ORDER BY i.supplied_at, i.id
        LIMIT 1) given ON true
  LEFT JOIN memory.supplied_item_verdicts use_verdict ON use_verdict.supplied_item_id = given.id
  LEFT JOIN LATERAL (
       SELECT (k.ran ->> 'exit_code')::bigint AS exit_code
         FROM jsonb_array_elements(facts.checks_run) k(ran)
        WHERE (k.ran ->> 'at')::timestamptz >= facts.last_change_at
        ORDER BY (k.ran ->> 'at')::timestamptz DESC
        LIMIT 1) last_check ON true
 WHERE c.decision IS NOT NULL
 ORDER BY c.created_at, c.record_id, c.lesson_id
