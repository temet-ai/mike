SELECT e.id AS event_id, e.session_id, decisions.learning_group(e.session_id) AS family,
       e.query, e.returned, e.used_references, e.created_at AS asked_at, e.used_final_at AS known_at,
       g.first_ten, g.turn_prompt, r.answers, r.id AS record_id, r.state AS asked_state,
       r.questions AS asked_questions, e.decided_as, n.state AS decided_on,
       asking.operator_turn_id AS turn_id, named.rows AS named
  FROM memory.search_events e
  LEFT JOIN memory.search_grades g ON g.event_id = e.id
  LEFT JOIN LATERAL (
       SELECT d.id, d.answers, d.state, d.questions
         FROM decisions.records d
        WHERE d.point = 'search_grade'
          AND d.question_set = $2
          AND d.mode IN ('on', 'shadow')
          AND d.created_at >= e.created_at
          AND d.composed -> 'verdict' ->> 'search_event_id' = e.id::text
        ORDER BY d.id DESC
        LIMIT 1) r ON g.event_id IS NOT NULL
  LEFT JOIN decisions.opportunities o ON e.decided_as IS NOT NULL
                                    AND o.point = 'search_grade'
                                    AND o.subject_key = 'search:' || e.decided_as
  LEFT JOIN decisions.snapshots n ON n.opportunity_id = o.id
  LEFT JOIN requests.requests asking ON asking.id = e.request_id
 -- The row behind each result, for the kinds whose rows learning can check. Null: the row is gone, or it is a
 -- lesson that was reworded after the search. A lesson comes with the digest of what it says, because it can
 -- still be reworded; the other rows only have to be there.
 CROSS JOIN LATERAL (
       SELECT coalesce(jsonb_object_agg(ref.reference,
                  CASE WHEN ref.origin = 'lesson'
                       THEN CASE WHEN l.revision = 1 + reworded.before
                                 THEN decisions.learning_origin('lesson', l.id::text) END
                       WHEN found.id IS NOT NULL
                       THEN jsonb_build_object('kind', ref.origin, 'id', found.id, 'digest', 'here') END),
                  '{}') AS rows
         FROM (SELECT p.*,
                      CASE split_part(p.reference, ':', 1)
                           WHEN 'session' THEN 'session' WHEN 'turn' THEN 'turn'
                           WHEN 'request' THEN 'request' WHEN 'mail' THEN 'message'
                           WHEN 'thread_entry' THEN 'thread_log' WHEN 'lesson' THEN 'lesson' END AS origin,
                      CASE WHEN p.key ~ '^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$' THEN p.key::uuid END AS as_uuid,
                      CASE WHEN p.key ~ '^[0-9]{1,18}$' THEN p.key END AS as_number
                 FROM (SELECT DISTINCT x.value ->> 'reference' AS reference,
                              substr(x.value ->> 'reference', strpos(x.value ->> 'reference', ':') + 1) AS key
                         FROM jsonb_array_elements(CASE WHEN jsonb_typeof(e.returned) = 'array'
                                                        THEN e.returned ELSE '[]'::jsonb END) x) p) ref
         LEFT JOIN sessions.sessions s ON ref.origin = 'session' AND s.session_uuid = ref.as_uuid
         LEFT JOIN memory.lessons l ON ref.origin = 'lesson' AND l.uuid = ref.as_uuid
         LEFT JOIN LATERAL (
              SELECT count(*) AS before
                FROM memory.lesson_changes c
               WHERE c.lesson_id = l.id AND c.field = 'text' AND c.changed_at <= e.created_at) reworded ON true
        CROSS JOIN LATERAL (
              SELECT CASE ref.origin WHEN 'session' THEN s.id::text
                                     WHEN 'message' THEN ref.as_uuid::text
                                     ELSE ref.as_number END AS id) found
        WHERE ref.origin IS NOT NULL) named
 WHERE e.tool = 'search_project_knowledge'
   AND e.created_at >= $1
   AND e.used_final_at IS NOT NULL
   AND cardinality(e.used_references) > 0
   AND e.session_id IS NOT NULL
 ORDER BY e.id
