-- Keep quiet points visible. A zero here says nothing about older training evidence.
WITH registered AS (
    SELECT DISTINCT point FROM decisions.learning_sources
), recent AS (
    SELECT o.point, i.axis, i.target_type, count(*) AS items,
           count(*) FILTER (WHERE coalesce(i.session_id, o.session_id, q.session_id,
                                           t.session_id) IS NOT NULL) AS with_a_session,
           count(*) FILTER (WHERE p.text_withdrawn_at IS NULL AND p.features ? i.question_key) AS with_recorded_inputs,
           max(o.first_asked_at) AS newest
      FROM decisions.opportunities o
      JOIN decisions.items i ON i.opportunity_id = o.id AND i.left_out_by IS NULL
      LEFT JOIN decisions.snapshots p ON p.opportunity_id = o.id
      LEFT JOIN requests.requests q ON q.id = coalesce(i.request_id, o.request_id)
      LEFT JOIN memory.operator_turns t ON t.id = coalesce(i.operator_turn_id, o.operator_turn_id)
     WHERE o.first_asked_at >= now() - make_interval(days => $(days))
       AND o.origin = 'live' AND o.mode = 'on' AND o.eligibility = 'eligible'
     GROUP BY o.point, i.axis, i.target_type
)
SELECT to_jsonb(row) FROM (
    SELECT p.point, r.axis, r.target_type, coalesce(r.items, 0) AS items,
           coalesce(r.with_a_session, 0) AS with_a_session,
           coalesce(r.with_recorded_inputs, 0) AS with_recorded_inputs, r.newest
      FROM registered p LEFT JOIN recent r USING (point)
     ORDER BY p.point, r.axis, r.target_type) row;
