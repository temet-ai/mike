WITH reviewer AS MATERIALIZED (
        SELECT s.id FROM sessions.sessions s
         WHERE s.session_uuid = $2 AND decisions.is_a_reviewers_session(s.id)
    ), pool AS MATERIALIZED (
        SELECT d.item_id, d.opportunity_id, d.axis, d.item_key, r.id AS reviewer, d.question, d.options,
               d.probability IS NULL
                   OR greatest(d.probability, 1 - d.probability) < 0.8 AS uncertain,
               d.eligibility = 'eligible'
                   AND CASE WHEN d.point = 'project_merge' THEN projects.pair_is_held(d.item_key)
                            ELSE hashtextextended(d.point || '/' || d.axis || '/' || d.item_key, 718) & 1 = 0 END
                   AS kept_for_random,
               d.eligibility = 'settled_by_rule' AS is_settled
          FROM decisions.decided_items d
         CROSS JOIN reviewer r
         WHERE d.point = $1
           AND d.session_id IS DISTINCT FROM r.id
           AND NOT EXISTS (SELECT 1 FROM decisions.visible_answers a
                            WHERE a.point = d.point AND a.item_key = d.item_key
                              AND (a.axis IS NULL OR a.axis = d.axis) AND a.shown_at <= now())
           AND d.decided_at >= now() - interval '30 days'
           AND (d.eligibility = 'eligible'
                OR (d.eligibility = 'settled_by_rule' AND d.reason = 'lesson_receipt'
                    AND d.point = 'supply_verdict' AND d.axis = 'next_message_corrects_memory'
                    AND btrim(d.state ->> 'operator_next_message') <> ''
                    AND EXISTS (SELECT 1 FROM decisions.lesson_receipts g
                                 WHERE g.supplied_item_id
                                       = substring(d.item_key FROM '^supplied_item:([0-9]{1,18})$')::bigint
                                   AND g.verdict IN ('used', 'ignored'))))
           AND d.left_out_by IS NULL
           AND d.state IS NOT NULL
           AND d.question IS NOT NULL
           AND jsonb_typeof(d.features -> d.question_key) = 'object'
           AND d.features -> d.question_key <> '{}'::jsonb
           AND EXISTS (SELECT 1 FROM decisions.learning_sources s
                        WHERE s.point = d.point AND s.axis IN (d.axis, '*')
                          AND s.source = 'blind_check' AND s.role = 'fit')
           AND (d.point = 'probe_session' OR d.session_id IS NULL
                OR NOT sessions.a_program_drives(d.session_id))
           AND (d.point <> 'semantic_tag' OR decisions.is_typed_correction(d.item_key))
           AND NOT EXISTS (SELECT 1
                             FROM decisions.blind_checks b
                             JOIN decisions.items i ON i.id = b.item_id
                             JOIN decisions.opportunities o ON o.id = i.opportunity_id
                            WHERE o.point = d.point AND i.axis = d.axis AND i.item_key = d.item_key)
    ), left_out AS MATERIALIZED (
        SELECT decisions.made_from_left_out(ARRAY(SELECT DISTINCT opportunity_id FROM pool)) AS opportunity_id
    ), one_per_item AS (
        SELECT DISTINCT ON (p.axis, p.item_key) p.*
          FROM pool p
         WHERE NOT EXISTS (SELECT 1 FROM left_out x WHERE x.opportunity_id = p.opportunity_id)
         ORDER BY p.axis, p.item_key, p.is_settled, p.item_id DESC
    ), sized AS (
        SELECT p.*, count(*) FILTER (WHERE p.kept_for_random) OVER () AS random_items,
               count(*) FILTER (WHERE NOT p.is_settled AND NOT p.kept_for_random AND p.uncertain) OVER () AS hard_items,
               count(*) FILTER (WHERE p.is_settled) OVER () AS settled_items
          FROM one_per_item p
    ), coin AS MATERIALIZED (
        SELECT random() < 0.25 AS hard_case, random() < 0.5 AS settled_case
    ), turned AS (
        SELECT s.*, h.draws_hard,
               h.draws_hard AND s.settled_items > 0 AND (c.settled_case OR s.hard_items = 0) AS draws_settled
          FROM sized s
         CROSS JOIN coin c
         CROSS JOIN LATERAL (
               SELECT s.hard_items + s.settled_items > 0 AND (c.hard_case OR s.random_items = 0) AS draws_hard) h
    ), chosen AS (
        SELECT t.*,
               CASE WHEN NOT t.draws_hard
                    THEN CASE WHEN t.hard_items + t.settled_items = 0 THEN 1.0 ELSE 0.75 END / t.random_items
                    ELSE CASE WHEN t.random_items = 0 THEN 1.0 ELSE 0.25 END
                         * CASE WHEN t.hard_items = 0 OR t.settled_items = 0 THEN 1.0 ELSE 0.5 END
                         / CASE WHEN t.draws_settled THEN t.settled_items ELSE t.hard_items END END AS chance
          FROM turned t
         WHERE CASE WHEN t.draws_settled THEN t.is_settled
                    WHEN t.draws_hard THEN NOT t.is_settled AND NOT t.kept_for_random AND t.uncertain
                    ELSE t.kept_for_random END
         ORDER BY random()
         LIMIT 1
    ), drawn AS (
        INSERT INTO decisions.blind_checks (item_id, session_id, offered, stratum, chance, is_uniform)
        SELECT item_id, reviewer, decisions.blind_offer(question, options),
               CASE WHEN is_settled THEN 'settled' WHEN uncertain THEN 'uncertain' ELSE 'confident' END,
               chance, NOT draws_hard
          FROM chosen
        RETURNING id, key
    )
SELECT n.id AS number, n.key FROM drawn n
