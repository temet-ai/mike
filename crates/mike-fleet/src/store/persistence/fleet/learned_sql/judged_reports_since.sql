WITH filed AS MATERIALIZED (
    SELECT DISTINCT ON (e.payload ->> 'note_uuid')
           e.payload ->> 'note_uuid' AS note_uuid, e.run_id
      FROM launch.fleet_events e
     WHERE e.kind = 'report_filed'
     ORDER BY e.payload ->> 'note_uuid', e.id
)
SELECT r.message_uuid AS "note_uuid!",
       f.run_id AS "run_id!",
       r.created_at AS "decided_at!",
       r.question_set AS "variant!",
       r.state AS "state!",
       r.answers,
       COALESCE(c.later, '[]'::jsonb) AS "later!: sqlx::types::Json<Vec<LaterCheck>>"
  FROM decisions.records r
  JOIN filed f ON f.note_uuid = r.message_uuid::text
  LEFT JOIN LATERAL (
        SELECT jsonb_agg(jsonb_build_object('receipt', t.id, 'command', t.command,
                                            'exit', t.exit_code, 'at', t.finished_at)) AS later
          FROM launch.fleet_events e
          JOIN launch.tree_checks t ON t.id = (e.payload ->> 'receipt_id')::bigint
         WHERE e.run_id = f.run_id
           AND e.kind = 'check_finished'
           AND e.payload ->> 'sha' = r.commit_sha
           AND t.finished_at > r.created_at
           AND t.exit_code IS NOT NULL
           AND t.state_after = t.state
       ) c ON true
 WHERE r.point = 'leaf_judge'
   AND r.mode = 'on'
   AND r.message_uuid IS NOT NULL
   AND r.commit_sha IS NOT NULL
   AND r.created_at >= $1
   AND r.state <> '{}'::jsonb
   AND r.composed -> 'verdict' ->> 'part_of' IS NULL
 ORDER BY r.id
