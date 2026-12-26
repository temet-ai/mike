WITH archived_stage AS (
    SELECT id FROM memory.lesson_stages WHERE code = 'archived'
),
trimmed_reason AS (
    SELECT id FROM memory.lesson_archived_reasons WHERE code = 'trimmed'
),
tried AS (
    SELECT i.lesson_id, count(*) AS supplied,
           count(*) FILTER (WHERE v.verdict <> 'not_applicable') AS judged,
           count(*) FILTER (WHERE v.verdict IN ('used', 'came_back')) AS used
      FROM memory.supplied_items i
      JOIN memory.lessons l ON l.id = i.lesson_id AND l.project_id = $1
      JOIN requests.requests carrier ON carrier.id = i.request_id
      LEFT JOIN decisions.independent_supply_verdicts v
             ON v.supplied_item_id = i.id
            AND (i.chance >= 1 OR (i.chance IS NULL AND i.decision_known IS NULL))
            AND NOT eval.is_excluded(i.session_id, carrier.operator_turn_id)
     GROUP BY i.lesson_id
),
active AS (
    SELECT l.id, l.stage_id, l.consolidation_count, l.created_at,
           ROW_NUMBER() OVER (ORDER BY COALESCE(t.judged, 0) DESC, l.created_at) AS rn
      FROM memory.lessons l
      CROSS JOIN archived_stage
      LEFT JOIN tried t ON t.lesson_id = l.id
     WHERE l.project_id = $1
       AND l.stage_id != archived_stage.id
       AND l.source_id NOT IN (SELECT so.id FROM memory.lesson_sources so WHERE so.code = 'worked_example')
       AND COALESCE(t.used, 0) = 0
       AND (t.judged >= 5
            OR (COALESCE(t.supplied, 0) = 0
                AND l.created_at < now() - interval '30 days'
                AND NOT EXISTS (SELECT 1 FROM memory.lesson_routes r
                                 WHERE r.lesson_id = l.id AND r.route = 'standing')))
),
excess AS (
    SELECT GREATEST(0, COUNT(*)::bigint - $2) AS n
      FROM memory.lessons l, archived_stage
     WHERE l.project_id = $1
       AND l.stage_id != archived_stage.id
       AND l.source_id NOT IN (SELECT so.id FROM memory.lesson_sources so
                                WHERE so.code = 'worked_example')
),
to_trim AS (
    SELECT a.id, a.stage_id, a.consolidation_count, a.created_at, a.rn, e.n
      FROM active a, excess e
     WHERE a.rn <= e.n
),
trimmed AS (
    UPDATE memory.lessons l
       SET stage_id = archived_stage.id,
           archived_at = NOW(),
           archived_reason_id = trimmed_reason.id
      FROM to_trim, archived_stage, trimmed_reason, memory.lesson_stages current_s
     WHERE l.id = to_trim.id
       AND current_s.id = to_trim.stage_id
    RETURNING l.id, l.uuid, l.text, l.project_id, l.agent_id, l.session_id,
              l.source_turn_id, current_s.code AS before_stage_code,
              to_trim.consolidation_count, to_trim.created_at, to_trim.rn, to_trim.n
),
audit AS (
    INSERT INTO memory.consolidation_actions (
        run_id, lesson_id, lesson_uuid, project_id, agent_id, session_id, session_uuid,
        source_turn_id, files_touched, lesson_text,
        action_kind_id, outcome_id, before_stage_id, after_stage_id, decided_by_id,
        rank_detail, injection_count
    )
    SELECT $3, t.id, t.uuid, t.project_id, t.agent_id, t.session_id, sess.session_uuid,
           t.source_turn_id, ot.files_touched, t.text,
           ak.id, oc.id, bs.id, after_s.id, db.id,
           jsonb_build_object(
               'rank', t.rn,
               'excess_n', t.n,
               'consolidation_count', t.consolidation_count,
               'created_at', t.created_at
           ),
           COALESCE(inj.injection_count, 0)
      FROM trimmed t
      LEFT JOIN sessions.sessions sess ON sess.id = t.session_id
      LEFT JOIN memory.operator_turns ot ON ot.id = t.source_turn_id
      JOIN memory.lesson_stages bs ON bs.code = t.before_stage_code
      JOIN memory.lesson_stages after_s ON after_s.code = 'archived'
      JOIN memory.consolidation_action_kinds ak ON ak.code = 'archived_trimmed'
      JOIN memory.consolidation_outcomes oc ON oc.code = 'applied'
      JOIN memory.consolidation_decided_by db ON db.code = 'rank_order'
      LEFT JOIN (
          SELECT lesson_id, count(*)::integer AS injection_count
            FROM memory.lesson_injections
           GROUP BY lesson_id
      ) inj ON inj.lesson_id = t.id
    RETURNING id
)
SELECT count(*) FROM trimmed
