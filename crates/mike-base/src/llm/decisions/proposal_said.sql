WITH decided AS (
    SELECT 'directive' AS kind, p.id, p.status = 'approved' AS accepted, p.decided_at
      FROM memory.directive_proposals p
     WHERE p.status IN ('approved', 'rejected') AND p.decided_at >= $1
    UNION ALL
    SELECT 'lesson', r.lesson_id, r.decision = 'accepted', r.decided_at
      FROM memory.lesson_placement_reviews r
     WHERE r.decided_at >= $1
), near AS MATERIALIZED (
    SELECT d.kind, d.id, d.accepted, d.decided_at,
           t.id AS turn_id, t.session_id, t.created_at AS typed_at, t.user_prompt AS words
      FROM decided d
      JOIN memory.operator_turns t
        ON t.created_at BETWEEN d.decided_at - interval '1 day' AND d.decided_at
       AND t.user_prompt ~ ('(^|[^0-9])' || d.id || '([^0-9]|$)')
), typed AS (
    SELECT n.* FROM near n WHERE decisions.is_typed_by_the_operator(n.turn_id)
)
SELECT t.kind, t.id, t.accepted, t.decided_at AS settled_at, t.turn_id, t.words,
       a.variant, a.axis, a.question_key, a.item_key, a.session_id, a.decided_at, a.features,
       a.answer AS incumbent, decisions.learning_group(t.session_id) AS group_key,
       recorded.call, shown.origins || decisions.learning_origin('turn', t.turn_id::text) AS origins
  FROM typed t
  JOIN LATERAL (
        SELECT i.*
          FROM decisions.decided_items i
         WHERE i.point = 'proposal_order'
           AND i.item_key = 'review:' || t.kind || ':' || t.id
           AND i.eligibility = 'eligible' AND i.left_out_by IS NULL
           AND i.decided_at <= t.typed_at
         ORDER BY i.decided_at DESC
         LIMIT 1) a ON true
  JOIN LATERAL (
        SELECT decisions.learning_call(a.point, a.variant, a.axis, a.item_key, a.decided_at, true) AS call
       ) recorded ON recorded.call ->> 'question_key' = a.question_key
  JOIN LATERAL (
        SELECT CASE WHEN bool_and(made.origins IS NOT NULL)
                    THEN jsonb_path_query_array(jsonb_agg(made.origins), '$[*][*]') END AS origins
          FROM decisions.items i
         CROSS JOIN LATERAL (
               SELECT split_part(i.item_key, ':', 2) AS kind,
                      substring(i.item_key FROM '^review:[a-z_]+:([0-9]{1,18})$')::bigint AS id) named
          LEFT JOIN LATERAL (
                SELECT jsonb_build_array(decisions.learning_origin('lesson', named.id::text)) AS origins
                 WHERE named.kind = 'lesson'
                UNION ALL
                SELECT CASE WHEN bool_and(e.operator_turn_id IS NOT NULL)
                            THEN jsonb_agg(DISTINCT decisions.learning_origin('turn', e.operator_turn_id::text)) END
                  FROM memory.directive_proposals p
                  JOIN memory.directive_proposal_evidence e ON e.proposal_id = p.id
                 WHERE named.kind = 'directive' AND named.id IN (p.id, p.superseded_by)
                HAVING named.kind = 'directive') made ON true
         WHERE i.opportunity_id = a.opportunity_id) shown ON shown.origins IS NOT NULL
 WHERE NOT EXISTS (
        SELECT 1
          FROM memory.proposal_impressions s
         WHERE s.subject = t.kind || ':' || t.id
           AND s.accept IS NOT NULL AND s.shown_at <= t.typed_at)
   AND NOT EXISTS (
        SELECT 1
          FROM decisions.visible_answers v
         WHERE v.point = 'proposal_order' AND v.item_key = a.item_key AND v.shown_at <= t.typed_at)
 ORDER BY t.kind, t.id, t.turn_id
