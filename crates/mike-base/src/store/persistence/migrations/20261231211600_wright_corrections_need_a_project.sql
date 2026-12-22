-- mike#570: the lesson proposer waits for a session's project before it looks at that session's
-- corrections, so corrections_without_result no longer reports them as never looked at.
SET LOCAL lock_timeout = '2s';

UPDATE wright.checks
   SET query = replace(query,
$old$       AND v.created_at < now() - make_interval(days => ($1->>'settle_days')::int)
$old$,
$new$       AND v.created_at < now() - make_interval(days => ($1->>'settle_days')::int)
       AND v.project_id <> projects.sentinel_id()
$new$),
       updated_at = now()
 WHERE name = 'corrections_without_result'
   AND query NOT LIKE '%sentinel_id%';
