-- One row for each supply whose receipt answers a question of the supply verdict, or whose next message does
-- ($2: the supplies read from it), and that no check by hand contradicts. $1: since when. Whether a lesson applied is taken only from a lesson that could have shown either
-- answer. Facts, numbers, answers and time are those of one decision: the traced one with its own
-- record, or for a supply that was never traced its newest record. program: the turn's prompt came from
-- a program and not from a person.
--
-- origins: the rows the facts were made from, each as it reads now: the lesson, the request that carried it,
-- its turn and the machine turns after it with their replies, the message that ended them and the call that
-- settled it. A turn without a reply has none to name. A lesson that says something else by now is left out,
-- because learning may not keep words that were changed. Blanks do not make other words.
--
-- moment_came: the exact moment of the lesson came in a tool call, or came nowhere. Only this shows the situation:
-- applied is also true for a session that just ran what the lesson had told it.
-- held_out: the session family already gave a test-only example of lesson_action before the ordinary source for the
-- same question was there. Such a family stays held out: nothing of it may train. followed: whether the session did
-- what the lesson orders before its moment, only for a lesson that could have shown either. names: what the lesson
-- names, where it was missed.
WITH held_out AS MATERIALIZED (
    SELECT e.group_key AS family
      FROM decisions.learning_examples e
      JOIN decisions.lesson_receipt_sources s ON s.source = 'lesson_action_v2' AND e.created_at < s.installed_at
     WHERE e.point = 'supply_verdict' AND e.source = 'lesson_action'
    UNION
    SELECT decisions.learning_group(kept.session_id)
      FROM (SELECT DISTINCT e.session_id
              FROM decisions.learning_examples e
              JOIN decisions.lesson_receipt_sources s
                ON s.source = 'lesson_action_v2' AND e.created_at < s.installed_at
             WHERE e.point = 'supply_verdict' AND e.source = 'lesson_action' AND e.session_id IS NOT NULL) kept
),
settled AS (
    SELECT g.supplied_item_id AS item_id, i.session_id, f.prompt_kind = 'launcher' AS program,
           i.lesson_id, i.request_id, q.operator_turn_id AS turn_id,
           coalesce(f.reply_window_segment_ids, '{}') AS later_turns,
           next.id AS next_request_id, next.operator_turn_id AS next_turn_id,
           g.source_key, g.available_at,
           CASE WHEN g.both_ways THEN g.applicable END AS applied,
           CASE g.verdict WHEN 'used' THEN true WHEN 'ignored' THEN false END AS acted,
           CASE WHEN v.hand_verdict IS NULL
                  OR (g.evidence ->> 'moment_came')::boolean = (v.hand_verdict <> 'not_applicable')
                THEN (g.evidence ->> 'moment_came')::boolean END AS moment_came,
           (g.evidence ->> 'acted')::boolean AS followed,
           coalesce(g.evidence -> 'names', '[]') AS names
      FROM decisions.lesson_receipts g
      JOIN memory.supplied_items i ON i.id = g.supplied_item_id
      JOIN requests.requests q ON q.id = i.request_id
      JOIN memory.turn_facts f ON f.operator_turn_id = q.operator_turn_id
      JOIN memory.lessons l ON l.id = i.lesson_id
      LEFT JOIN requests.requests next ON next.id = f.next_genuine_request_id
      LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = g.supplied_item_id
     WHERE i.supplied_at >= $1::timestamptz
       AND i.item_kind = 'lesson'
       AND regexp_replace(btrim(i.item_text), '\s+', ' ', 'g')
           = regexp_replace(btrim(l.text), '\s+', ' ', 'g')
       AND NOT eval.is_excluded(i.session_id, q.operator_turn_id)
       AND ((g.both_ways AND g.applicable IS NOT NULL) OR g.verdict IN ('used', 'ignored')
            OR i.id = ANY ($2::bigint[]))
       AND (v.hand_verdict IS NULL
            OR (g.applicable = (v.hand_verdict <> 'not_applicable')
                AND (g.verdict IS NULL OR g.verdict = 'not_applicable'
                     OR g.verdict = CASE v.hand_verdict WHEN 'came_back' THEN 'used'
                                                        WHEN 'corrected_anyway' THEN 'ignored'
                                                        ELSE v.hand_verdict END)))
),
traced AS (
    SELECT DISTINCT ON (s.item_id) s.item_id, o.first_asked_at AS decided_at, o.variant,
           coalesce(nullif(snap.state, '{}'), r.state) AS state, snap.features AS numbers, r.answers,
           r.question_set AS answered_variant
      FROM settled s
      JOIN decisions.opportunities o
        ON o.point = 'supply_verdict' AND o.subject_key = 'supplied_item:' || s.item_id
       AND o.origin = 'live'
      JOIN decisions.snapshots snap ON snap.opportunity_id = o.id
      LEFT JOIN decisions.attempts a ON a.opportunity_id = o.id AND a.role = 'active'
      LEFT JOIN decisions.records r ON r.id = coalesce(a.record_id, a.reused_record_id)
     WHERE snap.features <> '{}'::jsonb
     ORDER BY s.item_id, r.id IS NULL, o.first_asked_at DESC, o.id, a.asked_at DESC, a.id
),
recorded AS (
    SELECT DISTINCT ON (r.item_id) r.item_id, r.created_at AS decided_at, r.question_set AS variant,
           r.state, NULL::jsonb AS numbers, r.answers, r.question_set AS answered_variant
      FROM (SELECT (d.composed -> 'verdict' ->> 'item_id')::bigint AS item_id, d.id, d.created_at,
                   d.question_set, d.state, d.answers
              FROM decisions.records d
             WHERE d.point = 'supply_verdict' AND d.created_at >= $1::timestamptz) r
      JOIN settled s ON s.item_id = r.item_id
     WHERE NOT EXISTS (SELECT 1 FROM traced t WHERE t.item_id = r.item_id)
     ORDER BY r.item_id, r.created_at DESC, r.id DESC
)
SELECT s.item_id, s.session_id, own.family AS group_key, s.source_key,
       s.available_at, s.applied, s.moment_came, s.acted, s.followed, s.names,
       EXISTS (SELECT 1 FROM held_out h WHERE h.family = own.family) AS held_out, s.program, made_from.origins, one.decided_at, one.variant,
       one.state, one.numbers, one.answers, one.answered_variant
  FROM settled s
  JOIN (SELECT * FROM traced UNION ALL SELECT * FROM recorded) one ON one.item_id = s.item_id
 CROSS JOIN LATERAL (SELECT decisions.learning_group(s.session_id) AS family) own
 CROSS JOIN LATERAL (
       SELECT jsonb_agg(read.origin ORDER BY named.kind, named.id) AS origins
         FROM (SELECT v.kind, v.id
                 FROM (VALUES ('lesson', s.lesson_id), ('request', s.request_id),
                              ('request', s.next_request_id), ('turn', s.turn_id), ('turn', s.next_turn_id),
                              ('turn_answer', s.turn_id),
                              ('tool_use', substring(s.source_key FROM '^tool:([0-9]+)$')::bigint)) v(kind, id)
                WHERE v.id IS NOT NULL
               UNION
               SELECT k.kind, later.id
                 FROM unnest(s.later_turns) later(id) CROSS JOIN (VALUES ('turn'), ('turn_answer')) k(kind)) named
        CROSS JOIN LATERAL (SELECT decisions.learning_origin(named.kind, named.id::text) AS origin) read
        WHERE named.kind <> 'turn_answer' OR read.origin ->> 'digest' IS NOT NULL) made_from
 ORDER BY s.item_id
