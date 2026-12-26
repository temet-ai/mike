-- supply_turns and states are MATERIALIZED on purpose. The planner expects few judged supplies and
-- otherwise works the states of every session out again for each of them: over 170 s on 8,800
-- supplies, against 0.5 s this way.
--
-- A lesson in memory.prompt_only_lessons has the supplies of every text of its line as its record,
-- except those in the rules file ('standing'). due counts those too: a lesson with no other supply
-- then gets a row of zeros in place of the means its rules-file supplies gave it. The same holds for
-- verdicts by mike's own model, which count nowhere (mike#1126).
WITH prompt_only AS MATERIALIZED (
    SELECT lesson_id, text_id FROM memory.prompt_only_lessons
),
record_texts AS (
    SELECT l.id AS lesson_id, COALESCE(p.text_id, l.id) AS text_id,
           p.lesson_id IS NOT NULL AS prompt_only
      FROM memory.lessons l
      LEFT JOIN prompt_only p ON p.lesson_id = l.id
     WHERE l.retired_at IS NULL AND l.archived_at IS NULL
),
due AS (
    SELECT r.lesson_id
      FROM record_texts r
      JOIN memory.supplied_items i ON i.lesson_id = r.text_id AND i.item_kind = 'lesson'
      JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
      LEFT JOIN memory.lesson_situations held
        ON held.lesson_id = r.lesson_id AND held.embedding_model = $1
     GROUP BY r.lesson_id, held.refreshed_at
    HAVING held.refreshed_at IS NULL
        OR held.refreshed_at < now() - interval '1 day'
        OR max(greatest(v.judged_at, v.hand_checked_at)) > held.refreshed_at
),
judged AS (
    SELECT r.lesson_id, i.session_id, i.request_id,
           COALESCE(v.hand_verdict, v.verdict) = 'used' AS used
      FROM due
      JOIN record_texts r ON r.lesson_id = due.lesson_id
      JOIN memory.supplied_items i ON i.lesson_id = r.text_id AND i.item_kind = 'lesson'
      JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
     WHERE COALESCE(v.hand_verdict, v.verdict) IN ('used', 'ignored', 'not_applicable')
       AND NOT (r.prompt_only AND i.route = 'standing')
       AND decisions.verdict_writer(v.model, v.hand_verdict IS NOT NULL) <> 'our_model'
),
supply_turns AS MATERIALIZED (
    SELECT j.lesson_id, j.used, turn.id AS turn_id
      FROM judged j
     CROSS JOIN LATERAL (
         SELECT t.id
           FROM memory.operator_turns t
          WHERE t.session_id = j.session_id AND t.start_request_id <= j.request_id
          ORDER BY t.start_request_id DESC
          LIMIT 1) turn
),
turn_vectors AS (
    SELECT DISTINCT ON (item.operator_turn_id)
           item.operator_turn_id AS turn_id, item.session_id, item.embedding
      FROM memory.semantic_items item
     WHERE item.kind = 'turn_prompt'
       AND item.embedder_key = $2
       AND item.embedding IS NOT NULL
       AND item.session_id IN (SELECT session_id FROM judged)
     ORDER BY item.operator_turn_id, item.id DESC
),
states AS MATERIALIZED (
    SELECT v.turn_id,
           avg(v.embedding) OVER (
               PARTITION BY v.session_id ORDER BY t.created_at, t.id
               ROWS BETWEEN 3 PRECEDING AND CURRENT ROW) AS state
      FROM turn_vectors v
      JOIN memory.operator_turns t ON t.id = v.turn_id
),
means AS (
    SELECT s.lesson_id,
           avg(states.state) FILTER (WHERE s.used) AS used_mean,
           count(*) FILTER (WHERE s.used) AS used_n,
           avg(states.state) FILTER (WHERE NOT s.used) AS not_used_mean,
           count(*) FILTER (WHERE NOT s.used) AS not_used_n
      FROM supply_turns s
      JOIN states ON states.turn_id = s.turn_id
     GROUP BY s.lesson_id
)
INSERT INTO memory.lesson_situations
       (lesson_id, embedding_model, used_mean, used_n, not_used_mean, not_used_n, refreshed_at)
SELECT due.lesson_id, $1, m.used_mean, COALESCE(m.used_n, 0), m.not_used_mean,
       COALESCE(m.not_used_n, 0), now()
  FROM due
  LEFT JOIN means m ON m.lesson_id = due.lesson_id
 ORDER BY due.lesson_id
    ON CONFLICT (lesson_id, embedding_model) DO UPDATE
   SET used_mean = EXCLUDED.used_mean, used_n = EXCLUDED.used_n,
       not_used_mean = EXCLUDED.not_used_mean, not_used_n = EXCLUDED.not_used_n,
       refreshed_at = EXCLUDED.refreshed_at
