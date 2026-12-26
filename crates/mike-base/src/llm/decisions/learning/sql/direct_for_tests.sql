WITH due AS (
    SELECT gen_random_uuid() AS id, gen_random_uuid() AS attempt, name
      FROM unnest(ARRAY['default','fit','missing','explicit','redacted','other_host','old']) AS t(name)
), opportunities AS (
    INSERT INTO decisions.opportunities
           (id, point, variant, subject_key, group_key, eligibility, reason, first_asked_at, known_until)
    SELECT id, $1, $2, name, name,
           CASE WHEN name = 'explicit' THEN 'settled_by_rule' ELSE 'eligible' END,
           CASE WHEN name = 'explicit' THEN 'known' END, now(), now()
      FROM due
), items AS (
    INSERT INTO decisions.items (opportunity_id, question_key, axis, item_key, position, target_type)
    SELECT id, $3, $3, name, 0, 'yes_no' FROM due
    RETURNING id, opportunity_id
), snapshots AS (
    INSERT INTO decisions.snapshots (opportunity_id, state_hash, state, questions)
    SELECT id, name, CASE WHEN name <> 'redacted' THEN '{"task":"work"}'::jsonb END, $4
      FROM due
), attempts AS (
    INSERT INTO decisions.attempts
           (id, opportunity_id, role, origin, outcome, answerer, answerer_revision,
            asked_at, took_ms, timing, machine_uuid)
    SELECT attempt, id, 'active', CASE WHEN name = 'fit' THEN 'fresh' ELSE 'rule' END,
           'answered', 'local/test', CASE WHEN name = 'old' THEN 'old' ELSE $5 END, now(), 0,
           CASE WHEN name = 'fit' THEN
                '{"remaining":0,"decided":1,"lookup_us":2,"fallback_us":0,"elapsed_us":3}'::jsonb
                WHEN name <> 'missing' THEN
                '{"remaining":1,"decided":0,"lookup_us":1,"fallback_us":2,"elapsed_us":3}'::jsonb END,
           CASE WHEN name = 'other_host' THEN gen_random_uuid() ELSE $6 END
      FROM due
)
INSERT INTO decisions.effects
       (attempt_id, item_id, opportunity_id, consumer, action, status, decided_at)
SELECT due.attempt, items.id, due.id, 'caller', 'none', 'no_action', now() + interval '8 microseconds'
  FROM due JOIN items ON items.opportunity_id = due.id
