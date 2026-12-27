WITH asked AS (
    INSERT INTO decisions.opportunities
           (id, point, variant, subject_key, group_key, mode, eligibility, first_asked_at, known_until)
    SELECT gen_random_uuid(), 'lesson_relate', 'lesson_relate_placement_v2', $1, $1, 'on', 'eligible',
           now() - make_interval(days => 3 - n), now() - make_interval(days => 3 - n)
      FROM generate_series(1, 2) n
    RETURNING id, first_asked_at
), numbered AS (
    SELECT id, row_number() OVER (ORDER BY first_asked_at) AS n FROM asked
), facts AS (
    INSERT INTO decisions.snapshots (opportunity_id, state_hash, features)
    SELECT id, 'state ' || n,
           jsonb_build_object('covered_by', jsonb_build_object(
               'opt/rules/shown-' || n || '.md/closeness', 0.5, 'opt/none/is_none', 1),
               'home', jsonb_build_object('decision', n))
      FROM numbered
), about AS (
    INSERT INTO decisions.items (opportunity_id, question_key, axis, item_key, position, target_type)
    SELECT o.id, asks.axis, asks.axis, $1, 0, 'choice'
      FROM numbered o
     CROSS JOIN (VALUES ('covered_by'), ('home')) AS asks (axis)
    RETURNING id, opportunity_id, axis
), drawn AS (
    INSERT INTO decisions.blind_checks (item_id, session_id, offered, stratum, chance)
    SELECT a.id, 1, '[{"answer": "none", "value": "none"}, {"answer": "unsure", "value": "unsure"}]',
           'uncertain', 1
      FROM about a
      JOIN numbered o ON o.id = a.opportunity_id AND o.n = 1
    RETURNING id, item_id
)
INSERT INTO decisions.evidence
       (point, axis, item_key, state, value, writer, source, source_version, source_key,
        observed_at, available_at, stated_at)
SELECT 'lesson_relate', said.axis, $1, 'settled', said.value, 'operator', said.source, 1, said.source_key,
       now(), now(), now()
  FROM (SELECT a.axis, CASE a.axis WHEN 'home' THEN 'rule' ELSE 'none' END, 'blind_check', 'blind_check:' || d.id
          FROM drawn d
          JOIN about a ON a.id = d.item_id
        UNION ALL
        VALUES ('home', 'skill', 'blind_check', 'blind_check:999999999999999999'),
               ('home', 'agent', 'blind_check', 'check:1/turn:2'),
               ('home', 'memory', 'operator_placement', 'placement_review:7')
       ) AS said (axis, value, source, source_key)
