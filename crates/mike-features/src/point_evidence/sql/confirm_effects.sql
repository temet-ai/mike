WITH clocks AS (
        SELECT interval '5 seconds' AS may_differ
    ), classes AS MATERIALIZED (
        SELECT e.id, e.action, substring(e.destination FROM '^session:([0-9]+)$')::bigint AS session_id
          FROM decisions.effects e
         WHERE e.status = 'intended'
           AND e.consumer = 'session_class'
           AND e.decided_at >= $1
    ), directives AS MATERIALIZED (
        SELECT e.id, e.action,
               'requests.requests:' || substring(e.destination FROM '^directive:([0-9]+)/') AS source_ref,
               substring(e.destination FROM '/([a-z_]+)$') AS class
          FROM decisions.effects e
         WHERE e.status = 'intended'
           AND e.consumer = 'dossier_directives'
           AND e.decided_at >= $1
    ), sessions AS MATERIALIZED (
        SELECT e.id, i.question_key, e.effective #>> '{}' AS answer, o.session_id,
               substring(e.destination FROM '^session_verdict:([0-9]{1,18})$')::bigint AS verdict_id
          FROM decisions.effects e
          JOIN decisions.items i ON i.id = e.item_id
          JOIN decisions.opportunities o ON o.id = e.opportunity_id
         WHERE e.status = 'intended'
           AND e.consumer = 'session_record'
           AND e.decided_at >= $1
    ), cuts AS MATERIALIZED (
        SELECT e.id, e.effective #>> '{}' AS answer, a.asked_at,
               substring(e.destination FROM '^cut:([0-9]+)$')::bigint AS request_id
          FROM decisions.effects e
          JOIN decisions.attempts a ON a.id = e.attempt_id
         WHERE e.status = 'intended'
           AND e.consumer = 'cut_review'
           AND e.decided_at >= $1
    ), proven AS (
        SELECT c.id, 'session_kind:' || s.id || '/' || COALESCE(s.kind_rule, 'none') AS receipt,
               now() AS arrived_at
          FROM classes c
          JOIN sessions.sessions s ON s.id = c.session_id
         WHERE (c.action = 'leave_out') = (COALESCE(s.kind_rule, 'none') IN ('probe', 'jev_probe'))
        UNION ALL
        (SELECT DISTINCT ON (w.id) w.id, 'dossier_entry:' || d.id, d.recorded_at
          FROM directives w
          JOIN memory.dossier_entries d
            ON d.kind = 'directive' AND d.source_ref = w.source_ref AND d.data ->> 'class' = w.class
         WHERE CASE w.action
                    WHEN 'allow' THEN d.data ->> 'polarity' = 'allow'
                    WHEN 'forbid' THEN d.data ->> 'polarity' = 'forbid'
                    WHEN 'left_to_the_words' THEN d.data ->> 'decided_by' = 'word_rule'
                    ELSE d.status = 'withdrawn' END
         ORDER BY 1, 2)
        UNION ALL
        SELECT w.id, 'session_verdict:' || v.id, v.created_at
          FROM sessions w
          JOIN session_judges.verdicts v
            ON v.id = w.verdict_id AND v.session_id = w.session_id AND v.mode = 'live'
          JOIN session_judges.outcomes o ON o.id = v.outcome_id
         WHERE CASE w.question_key
                    WHEN 'outcome' THEN o.code = w.answer
                    WHEN 'quality' THEN abs(v.quality_score * 4 - w.answer::numeric) <= 0.5 END
        UNION ALL
        SELECT c.id, 'response_cut:' || r.request_id, r.judged_at
          FROM cuts c
          JOIN requests.response_cuts r ON r.request_id = c.request_id
         CROSS JOIN clocks k
         WHERE r.judged_at >= c.asked_at - k.may_differ
           AND r.judged_weasel::text = c.answer
    )
UPDATE decisions.effects e
   SET status = 'delivered', receipt = p.receipt, deliveries = 1,
       delivered_at = greatest(p.arrived_at, e.decided_at)
  FROM proven p
 WHERE e.id = p.id
