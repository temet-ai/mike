WITH judged AS (
        SELECT DISTINCT ON (r.session_id) r.session_id, r.created_at AS decided_at,
               ARRAY(SELECT DISTINCT m[1]
                       FROM regexp_matches(r.state ->> 'first_ask', '(?:issue |#)([0-9]{2,5})\M', 'g') m) AS issues
          FROM decisions.records r
         WHERE r.point = 'session_judge'
           AND r.created_at >= $1
           AND r.outcome = 'ok'
           AND NOT EXISTS (SELECT 1 FROM eval.population_exclusions x
                            WHERE x.session_id = r.session_id AND x.withdrawn_at IS NULL)
         ORDER BY r.session_id, r.id DESC
    ), scoped AS (
        SELECT j.session_id, j.decided_at, j.issues[1] AS issue
          FROM judged j
         WHERE cardinality(j.issues) = 1
    ), landed AS (
        SELECT s.session_id, max(ce.at) AS last_commit_at
          FROM scoped s
          JOIN workspace.change_events ce ON ce.session_id = s.session_id
         WHERE ce.kind = 'commit'
           AND ce.detail ->> 'author' IN ('shell', 'tool_call', 'fleet_seat_trailer')
           AND NOT ce.detail ? 'inferred'
           AND ce.detail ->> 'branch' ~ ('(^|[^0-9])' || s.issue || '([^0-9]|$)')
         GROUP BY s.session_id
    ), merged AS (
        SELECT l.session_id, 'tool_use:' || u.id AS proof, res.created_at AS landed_at
          FROM landed l
          JOIN tools.uses u ON u.session_id = l.session_id AND u.tool_name = 'Bash'
           AND u.input ->> 'command' ~ '\mgh pr merge\M'
           AND u.created_at >= l.last_commit_at
          JOIN tools.results res ON res.tool_use_id = u.id AND NOT res.is_error
        UNION ALL
        SELECT l.session_id, 'change_event:' || p.id, p.at
          FROM landed l
          JOIN workspace.change_events p ON p.session_id = l.session_id AND p.kind = 'push'
           AND p.detail ->> 'ref' ~ '/(main|master)$'
           AND p.detail ->> 'author' IN ('shell', 'tool_call', 'fleet_seat_trailer')
           AND p.at >= l.last_commit_at
    )
SELECT DISTINCT ON (s.session_id) s.session_id, s.decided_at, s.issue, m.proof, m.landed_at,
       decisions.learning_group(s.session_id) AS group_key,
       ARRAY(SELECT t.id FROM memory.operator_turns t
              WHERE t.session_id = s.session_id AND t.created_at <= s.decided_at
              ORDER BY t.id) AS turn_ids
  FROM scoped s
  JOIN merged m ON m.session_id = s.session_id
 ORDER BY s.session_id, m.landed_at, m.proof
