-- Select one current job per question. Earlier completed run IDs come from
-- the worker's local history. No session names or identifiers leave this query.
WITH prior AS (
    SELECT point, variant, axis, train_ids, train_ids || calibration_ids || test_ids AS used_ids
    FROM decisions.learning_runs WHERE id = ANY(:'completed'::bigint[])
), newest AS (
    SELECT DISTINCT ON (point, variant, axis)
        id, point, variant, axis, train_ids, manifest_digest, counts, policy
    FROM decisions.learning_runs
    WHERE point IN ('turn_judge', 'correction_classifier', 'lesson_supply', 'supply_verdict')
      AND axis IN ('check_happened', 'shipment_happened', 'reaction', 'delivery',
                   'finds_fault', 'corrects_prior_turn', 'interjection_kind', 'shipped_irreversibly',
                   'backed_by_a_check', 'applicable', 'used', 'situation_met')
    ORDER BY point, variant, axis, id DESC
)
SELECT json_build_object(
    'id', r.id, 'point', r.point, 'variant', r.variant, 'axis', r.axis,
    'manifest_digest', r.manifest_digest, 'policy', r.policy,
    'train', r.counts->'train', 'calibration', r.counts->'calibration', 'test', r.counts->'test',
    'prior_invalid', EXISTS (
        SELECT unnest(p.used_ids)
        EXCEPT SELECT id FROM decisions.learning_evidence
            WHERE id = ANY(p.used_ids) AND role = 'fit' AND decisions.learning_example_stands(id)
    ),
    'fresh', (SELECT count(*) FROM (
        SELECT group_key FROM decisions.learning_examples WHERE id = ANY(r.train_ids)
        EXCEPT SELECT group_key FROM decisions.learning_examples WHERE id = ANY(p.train_ids)
    ) groups)
)
FROM newest r LEFT JOIN prior p USING (point, variant, axis)
ORDER BY r.id;
