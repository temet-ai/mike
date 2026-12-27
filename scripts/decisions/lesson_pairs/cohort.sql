-- Every settled answer to "did this lesson apply to the work?" with the one recorded decision it belongs to, and
-- all the lessons that decision was asked about. The words are the ones the decision itself was given: nothing is
-- rebuilt from a later prompt, reply or lesson text. Read in one snapshot. Whatever fails a check leaves with a
-- reason and no words.
-- "arm" is what the decision did: supplied (the session saw the lesson) or withheld (it did not).
BEGIN TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL timezone = 'UTC';

WITH evidence AS MATERIALIZED (
    SELECT e.*, decisions.learning_group(e.session_id) AS family,
           (substring(e.item_key FROM '^supplied_item:([0-9]+)$'))::bigint AS supplied_id,
           (substring(e.item_key FROM '^lesson_candidate:([0-9]+)$'))::bigint AS held_id
      FROM decisions.learning_evidence e
     WHERE e.point = 'lesson_supply' AND e.variant = 'lesson_selection_v1' AND e.axis = 'applicable'
), blocked AS (
    SELECT group_key AS key FROM decisions.learning_reserved_groups
     UNION
    SELECT unnest(ARRAY[group_key, family, 'item:' || item_key]) FROM evidence WHERE role = 'test_only'
), sources AS MATERIALIZED (
    SELECT e.id, i.lesson_id, i.request_id, i.item_text AS words, i.decision_attempt, i.supplied_at,
           i.score::float8 AS recorded_score,
           'supplied' AS arm,
           (i.item_kind = 'lesson' AND i.route <> 'standing'
            AND i.chosen_by IS DISTINCT FROM 'step' AND i.given_at IS DISTINCT FROM 'step') AS is_a_choice,
           (e.source = 'lesson_receipt' AND g.writer = 'session' AND g.both_ways
            AND g.applicable::text = e.target AND g.source_key = e.source_key
            AND g.available_at = e.available_at
            -- A later extractor can write the same receipt again. The one this case was made from must be on
            -- record from before the case, and the receipt of today must still say the same.
            AND EXISTS (
                SELECT FROM decisions.lesson_receipt_log made
                 WHERE made.supplied_item_id = i.id AND made.writer = 'session' AND made.both_ways
                   AND made.applicable::text = e.target AND made.source_key = e.source_key
                   AND made.available_at = e.available_at AND made.recorded_at <= e.created_at)
            AND (v.hand_verdict IS NULL OR g.applicable = (v.hand_verdict <> 'not_applicable'))) AS is_proven
      FROM evidence e
      JOIN memory.supplied_items i ON i.id = e.supplied_id AND i.session_id = e.session_id
      LEFT JOIN decisions.lesson_receipts g ON g.supplied_item_id = i.id
      LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
     UNION ALL
    SELECT e.id, g.lesson_id, g.request_id, NULL, NULL, NULL, NULL, 'withheld', true,
           (e.source IN ('lesson_past_hold', 'lesson_kept_back') AND g.writer = 'session' AND g.both_ways
            AND g.applicable::text = e.target AND g.source_key = e.source_key
            AND g.available_at = e.available_at AND g.recorded_at <= e.created_at
            AND (EXISTS (SELECT FROM decisions.lesson_holds h WHERE h.item_id = g.item_id)
                 OR EXISTS (SELECT FROM decisions.past_lesson_holds h WHERE h.item_id = g.item_id)))
      FROM evidence e
      JOIN decisions.lesson_candidate_receipts g ON g.item_id = e.held_id AND g.session_id = e.session_id
), matches AS MATERIALIZED (
    -- A supply that names no decision belongs to the one decision that sent this lesson to this session just
    -- before it. More than one, or none, and the case is left out.
    SELECT s.id, n.id AS item_id, n.opportunity_id, a.id AS attempt_id, a.asked_at, f.action,
           count(*) OVER (PARTITION BY s.id) AS found
      FROM sources s
      JOIN evidence e ON e.id = s.id
      JOIN decisions.opportunities o ON o.point = 'lesson_supply' AND o.session_id = e.session_id
      JOIN decisions.attempts a ON a.opportunity_id = o.id AND a.role = 'active' AND a.outcome = 'answered'
      JOIN decisions.items n ON n.opportunity_id = o.id AND n.left_out_by IS NULL
           AND n.question_key = 'lesson_' || s.lesson_id
      JOIN decisions.effects f ON f.item_id = n.id AND f.attempt_id = a.id AND f.failure IS NULL
     WHERE CASE WHEN s.arm = 'withheld' THEN n.id = e.held_id AND f.action IN ('held', 'not_yet')
                ELSE f.action = 'sent'
                     AND CASE WHEN s.decision_attempt IS NOT NULL THEN a.id = s.decision_attempt
                              ELSE a.asked_at BETWEEN s.supplied_at - interval '2 minutes' AND s.supplied_at END
                END
), joined AS MATERIALIZED (
    SELECT e.id, e.target, e.source, e.revision, e.family, e.decided_at, e.known_at, s.arm, s.lesson_id,
           s.recorded_score,
           CASE WHEN e.features ->> 'no_prompt_match' = '0' THEN (e.features ->> 'prompt_match')::float8 END
               AS stored_match,
           m.opportunity_id, m.attempt_id, m.asked_at, m.action,
           r.state,
           CASE
           WHEN e.role <> 'fit' OR e.source_version <> 1 THEN 'not_a_receipt'
           WHEN e.source NOT IN ('lesson_receipt', 'lesson_past_hold', 'lesson_kept_back') THEN 'not_a_receipt'
           WHEN decisions.learning_example_stands(e.id) IS NOT TRUE THEN 'withdrawn'
           WHEN (e.group_key = e.family) IS NOT TRUE THEN 'session_family_changed'
           WHEN EXISTS (SELECT FROM blocked b WHERE b.key IN (e.group_key, e.family, 'item:' || e.item_key))
               THEN 'reserved'
           WHEN EXISTS (SELECT FROM evidence x WHERE x.item_key = e.item_key AND x.target <> e.target)
               THEN 'conflicting'
           WHEN s.id IS NULL OR s.is_proven IS NOT TRUE THEN 'receipt_unproven'
           WHEN s.is_a_choice IS NOT TRUE THEN 'not_a_choice'
           WHEN eval.has_seen_excluded(e.session_id, s.request_id, e.available_at) IS NOT FALSE
                OR eval.lesson_has_seen_excluded(s.lesson_id) IS NOT FALSE THEN 'left_out'
           WHEN m.id IS NULL THEN 'no_recorded_decision'
           WHEN m.found > 1 THEN 'several_decisions'
           WHEN r.id IS NULL OR seen.opportunity_id IS NULL OR r.text_withdrawn_at IS NOT NULL
                OR seen.text_withdrawn_at IS NOT NULL OR decisions.holds_left_out_text(m.opportunity_id) IS NOT FALSE
               THEN 'text_withdrawn'
           WHEN cardinality(seen.missing) > 0 OR cardinality(seen.cut) > 0 THEN 'input_incomplete'
           WHEN m.asked_at > e.decided_at OR o.known_until > e.decided_at + interval '1 minute'
               THEN 'decided_earlier'
           WHEN coalesce(btrim(r.state ->> 'task'), '') = '' THEN 'request_missing'
           WHEN coalesce(btrim(r.state -> 'lessons' -> s.lesson_id::text ->> 'text'), '') = ''
               THEN 'lesson_missing'
           WHEN s.words IS NOT NULL
                AND left(s.words, 700) <> r.state -> 'lessons' -> s.lesson_id::text ->> 'text'
               THEN 'lesson_differs'
           END AS reason
      FROM evidence e
      LEFT JOIN sources s ON s.id = e.id
      LEFT JOIN matches m ON m.id = e.id AND (m.found = 1 OR m.item_id = (
           SELECT min(other.item_id) FROM matches other WHERE other.id = e.id))
      LEFT JOIN decisions.opportunities o ON o.id = m.opportunity_id
      LEFT JOIN decisions.attempts a ON a.id = m.attempt_id
      LEFT JOIN decisions.records r ON r.id = coalesce(a.record_id, a.reused_record_id)
      LEFT JOIN decisions.snapshots seen ON seen.opportunity_id = m.opportunity_id
), requests AS MATERIALIZED (
    SELECT DISTINCT ON (opportunity_id) opportunity_id, attempt_id, family, asked_at, state
      FROM joined WHERE reason IS NULL ORDER BY opportunity_id, id
), candidates AS (
    SELECT q.opportunity_id,
           json_agg(json_build_object(
               'lesson', c.lesson_id, 'text', q.state -> 'lessons' -> c.lesson_id::text ->> 'text',
               'action', c.action, 'stands', NOT eval.lesson_has_seen_excluded(c.lesson_id))
               ORDER BY c.lesson_id) AS lessons
      FROM requests q
     CROSS JOIN LATERAL (
           SELECT split_part(n.question_key, '_', 2)::bigint AS lesson_id, min(f.action) AS action
             FROM decisions.items n
             LEFT JOIN decisions.effects f ON f.item_id = n.id AND f.attempt_id = q.attempt_id
                  AND f.failure IS NULL
            WHERE n.opportunity_id = q.opportunity_id AND n.left_out_by IS NULL
              AND n.question_key ~ '^lesson_[0-9]{1,18}$'
            GROUP BY 1) c
     GROUP BY q.opportunity_id
), output AS (
    SELECT 0 AS part, NULL::bigint AS position, json_build_object(
        'policy', (SELECT r.policy FROM decisions.learning_runs r
                    WHERE r.point = 'lesson_supply' AND r.variant = 'lesson_selection_v1' AND r.axis = 'applicable'
                    ORDER BY r.id DESC LIMIT 1),
        'evidence', (SELECT count(*) FROM evidence),
        'left_out', (SELECT coalesce(json_agg(json_build_object(
                         'arm', coalesce(arm, 'unknown'), 'reason', reason, 'answer', target, 'cases', n)
                         ORDER BY arm, reason, target), '[]'::json)
                       FROM (SELECT arm, reason, target, count(*) AS n FROM joined
                              WHERE reason IS NOT NULL GROUP BY 1, 2, 3) why)) AS line
     UNION ALL
    SELECT 1, row_number() OVER (ORDER BY q.asked_at, q.opportunity_id), json_build_object(
        'request', q.opportunity_id, 'family', q.family, 'asked_at', q.asked_at,
        'task', q.state ->> 'task', 'earlier_ask', q.state ->> 'earlier_ask',
        'last_action', q.state ->> 'last_assistant_action', 'candidates', c.lessons,
        'settled', (SELECT json_agg(json_build_object(
                        'id', j.id, 'lesson', j.lesson_id, 'arm', j.arm, 'action', j.action,
                        'applied', j.target, 'decided_at', j.decided_at, 'known_at', j.known_at,
                        'revision', j.revision, 'recorded_score', j.recorded_score,
                        'stored_match', j.stored_match) ORDER BY j.id)
                      FROM joined j WHERE j.reason IS NULL AND j.opportunity_id = q.opportunity_id))
      FROM requests q JOIN candidates c USING (opportunity_id)
)
SELECT line FROM output ORDER BY part, position;
COMMIT;
