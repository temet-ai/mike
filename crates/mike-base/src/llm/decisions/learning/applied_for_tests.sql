WITH due AS (
    SELECT gen_random_uuid() AS id, gen_random_uuid() AS attempt, item_key
      FROM unnest($2::text[]) AS item_key
), opportunities AS (
    INSERT INTO decisions.opportunities
           (id, point, variant, subject_key, group_key, eligibility, first_asked_at, known_until)
    SELECT id, $4, $5, item_key, item_key, 'eligible', now(), now() FROM due
), items AS (
    INSERT INTO decisions.items (opportunity_id, question_key, axis, item_key, position, target_type)
    SELECT id, $6, $6, item_key, 0, 'yes_no' FROM due
    RETURNING id, opportunity_id
), snapshots AS (
    INSERT INTO decisions.snapshots (opportunity_id, state_hash, questions)
    SELECT id, 'h', jsonb_build_object($6::text, '{"type": "noul"}'::jsonb) FROM due
), attempts AS (
    INSERT INTO decisions.attempts
           (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at)
    SELECT attempt, id, 'active', 'fresh', 'answered', 'local/learned', 'test', now() FROM due
), answers AS (
    INSERT INTO decisions.attempt_answers
           (attempt_id, item_id, opportunity_id, method, decides, artifact_id, answer)
    SELECT due.attempt, items.id, due.id, 'learned', true, $1, $3
      FROM due JOIN items ON items.opportunity_id = due.id
)
INSERT INTO decisions.effects
       (attempt_id, item_id, opportunity_id, consumer, action, status, decided_at, effective,
        overridden_by)
SELECT due.attempt, items.id, due.id, 'caller', 'none', 'no_action', now(), $7, $8
  FROM due JOIN items ON items.opportunity_id = due.id
