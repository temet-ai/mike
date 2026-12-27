-- The lessons that a prompt's decision kept back for sure (decisions.lesson_holds, asked again on every read), whose
-- window shows whether they came up all the same. $1 pins the read. What selection_supplies.sql leaves out because of its lesson, its session or what that
-- session had seen is left out here too, and so is a lesson that matched its prompt too weakly to be put to a fit.
-- A lesson counts once for a turn of an agent, with its first decision there: the later ones are read from the
-- same work. Its numbers are those the decision saw. They cannot be worked out again, so without them there is no
-- case. turns: every turn those numbers came from, as in selection_supplies.sql.
-- Where no receipt can say it, a session may have read it (decisions.lesson_readings). applied is then NULL and the
-- three answers of the reading are given as they are: what they say together depends on the lesson's inputs.
WITH first AS MATERIALIZED (
    SELECT DISTINCT ON (h.session_id, h.turn_id, h.agent, h.lesson_id)
           g.item_id, g.lesson_id, g.lesson_revision, g.session_id, g.request_id, g.applicable, g.both_ways,
           g.revision, g.available_at, g.writer, g.source, g.source_key, h.opportunity_id, h.question_key,
           h.attempt_id, h.asked_at, h.turn_id
      FROM decisions.lesson_candidate_receipts g
      JOIN decisions.lesson_holds h ON h.item_id = g.item_id
     WHERE g.recorded_at <= $1
       AND h.question_key LIKE 'lesson\_%'
     ORDER BY h.session_id, h.turn_id, h.agent, h.lesson_id, h.asked_at, g.item_id
),
told AS MATERIALIZED (
    SELECT f.item_id, f.lesson_id, f.lesson_revision, f.session_id, f.request_id, f.applicable AS applied,
           NULL::boolean AS about_the_work, NULL::boolean AS asked_situation, NULL::boolean AS comes_up,
           f.revision, f.available_at, f.writer, f.source, f.source_key, f.opportunity_id, f.question_key,
           f.attempt_id, f.asked_at, f.turn_id
      FROM first f
     WHERE f.both_ways AND f.applicable IS NOT NULL
     UNION ALL
    SELECT r.item_id, r.lesson_id, r.lesson_revision, r.session_id, r.request_id, NULL,
           r.about_the_work, r.asked_situation, r.comes_up,
           r.revision, r.known_at, 'session', 'session_observation_v1', 'item:' || r.item_id, r.opportunity_id,
           r.question_key, r.attempt_id, r.asked_at, r.turn_id
      FROM decisions.lesson_readings r
     WHERE r.is_live AND r.known_at <= $1
),
kept AS MATERIALIZED (
    SELECT f.*, split_part(root.family, ':', 2)::bigint AS family_id
      FROM told f
      JOIN memory.lessons rule ON rule.id = f.lesson_id AND rule.revision = f.lesson_revision
      JOIN memory.lesson_sources src ON src.id = rule.source_id
     CROSS JOIN LATERAL decisions.learning_group(f.session_id) AS root(family)
     WHERE src.code <> 'worked_example'
       AND coalesce(rule.topic, '') NOT LIKE 'technique:%'
       AND decisions.learning_origin_now('lesson', rule.id::text) IS NOT NULL
       AND NOT eval.lesson_has_seen_excluded(rule.id)
       AND NOT eval.has_seen_excluded(f.session_id, f.request_id, f.available_at)
       AND NOT EXISTS (
           SELECT 1 FROM decisions.learning_reserved_groups kept_back
            WHERE kept_back.group_key = root.family)
)
SELECT k.item_id AS candidate_id, k.lesson_id, k.session_id, k.family_id, k.request_id,
       k.asked_at AS decided_at, k.applied, k.about_the_work, k.asked_situation, k.comes_up, k.revision, k.available_at, k.writer, k.source,
       k.source_key, made.turns, decisions.learning_origin('lesson', k.lesson_id::text) AS lesson_row,
       seen.features -> k.question_key AS recorded,
       coalesce(asked.served_model, asked.model_requested) AS asked_model,
       (asked.answers -> k.question_key ->> 'noul')::float8 AS asked_chance
  FROM kept k
  JOIN decisions.attempts a ON a.id = k.attempt_id
  JOIN decisions.snapshots seen ON seen.opportunity_id = k.opportunity_id
  JOIN memory.operator_turns turn ON turn.id = k.turn_id
  LEFT JOIN decisions.records asked ON asked.id = a.record_id AND asked.outcome = 'ok'
 CROSS JOIN LATERAL (
       SELECT array_agg(DISTINCT source.turn_id ORDER BY source.turn_id) AS turns
         FROM (SELECT turn.id AS turn_id
               UNION ALL
               (SELECT t.id
                  FROM memory.operator_turns t
                 WHERE t.session_id = k.session_id
                   AND (t.created_at, t.id) <= (turn.created_at, turn.id)
                   AND EXISTS (SELECT 1 FROM memory.semantic_items v
                                WHERE v.operator_turn_id = t.id AND v.session_id = t.session_id
                                  AND v.kind = 'turn_prompt')
                 ORDER BY t.created_at DESC, t.id DESC
                 LIMIT 4)
               UNION ALL
               (SELECT t.id
                  FROM memory.operator_turns t
                 WHERE t.session_id = k.session_id AND t.created_at < turn.created_at
                   AND t.closed_at <= k.asked_at
                   AND (t.opened_by IS NULL OR t.opened_by = 'operator')
                 ORDER BY t.created_at DESC
                 LIMIT 1)) source) made
 WHERE NOT EXISTS (
       SELECT 1 FROM decisions.lesson_draws d
        WHERE d.attempt_id = k.attempt_id AND d.lesson_id = k.lesson_id AND d.stage = 'match')
 ORDER BY k.asked_at, k.item_id
