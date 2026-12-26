WITH rows AS MATERIALIZED (
    SELECT * FROM decisions.learning_evidence
     WHERE point = $1 AND variant = $2 AND axis = $3
), since AS (
    SELECT min(activated_at) AS at
      FROM decisions.learning_activations
     WHERE point = $1 AND variant = $2 AND axis = $3
), fitted AS MATERIALIZED (
    SELECT DISTINCT r.id
      FROM since
      JOIN rows r ON r.decided_at >= since.at
      JOIN decisions.items i ON i.item_key = r.item_key AND i.axis = r.axis
      JOIN decisions.attempt_answers w ON w.item_id = i.id
     WHERE w.method = 'learned' AND w.decides
), families AS MATERIALIZED (
    SELECT s.session_id, decisions.learning_group(s.session_id) AS family
      FROM (SELECT DISTINCT session_id FROM rows WHERE session_id IS NOT NULL) s
)
SELECT r.id, r.item_key, r.group_key, f.family, r.decided_at, r.known_at, r.features, r.target,
       CASE WHEN fitted.id IS NULL AND kept.is_todays THEN r.incumbent END AS incumbent,
       p.answer AS replayed,
       CASE WHEN p.answer IS NOT NULL THEN $4
            WHEN fitted.id IS NULL AND kept.is_todays AND r.incumbent IS NOT NULL THEN $6 END AS answerer,
       r.writer, r.source, r.source_version, r.role, r.whole_point,
       CASE WHEN $5 THEN coalesce(r.ask, call.ask) END AS ask,
       coalesce(stated.offered, kept.offered) AS offered
  FROM rows r
  LEFT JOIN fitted ON fitted.id = r.id
  LEFT JOIN LATERAL (
        SELECT decisions.learning_call(r.point, r.variant, r.axis, r.item_key, r.decided_at, true) AS ask
         WHERE $5 AND r.ask IS NULL) call ON true
  LEFT JOIN LATERAL (
        SELECT jsonb_build_object(
                   'type', CASE q.value ->> 'type' WHEN 'noul' THEN 'yes_no' ELSE q.value ->> 'type' END,
                   'options', CASE WHEN q.value ->> 'type' = 'choice'
                                   THEN (SELECT jsonb_agg(o.option)
                                           FROM jsonb_object_keys(q.value -> 'criteria') AS o (option)) END) AS offered
          FROM jsonb_each(r.ask -> 'questions') q
         WHERE q.key = r.ask ->> 'question_key'
            OR (NOT r.ask ? 'question_key'
                AND (SELECT count(*) FROM jsonb_object_keys(r.ask -> 'questions')) = 1)) stated ON true
  LEFT JOIN LATERAL (
        SELECT jsonb_build_object('type', i.target_type, 'options', i.options) AS offered,
               EXISTS (SELECT 1 FROM decisions.attempts a
                        WHERE a.opportunity_id = o.id AND a.role = 'active'
                          AND a.outcome IN ('answered', 'partly_answered')
                          AND (NOT $7 OR (o.eligibility = 'eligible' AND a.origin = 'rule'))
                          AND (a.answerer_revision = $6
                               OR starts_with(a.answerer_revision, $6 || '+'))) AS is_todays
          FROM decisions.items i
          JOIN decisions.opportunities o ON o.id = i.opportunity_id
         WHERE i.item_key = r.item_key AND i.axis = r.axis AND o.point = r.point AND o.variant = r.variant
         ORDER BY abs(extract(epoch FROM o.first_asked_at - r.decided_at)), i.id DESC
         LIMIT 1) kept ON true
  LEFT JOIN families f ON f.session_id = r.session_id
  LEFT JOIN decisions.learning_replays p ON NOT $7 AND p.example_id = r.id AND p.model = $4
 ORDER BY r.id
