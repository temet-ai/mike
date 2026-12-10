-- #671: every machine runs #628, which reads a follow-up's fixer machine by fixer_machine_uuid. The
-- text copy fixer_machine and its sync trigger go. The handed_off CHECK moves to the uuid, and the
-- stored query of the check wright_followups takes the fixer's name from projects.machines, so it
-- keeps reporting evidence->>'fixer_machine' without the column.
SET LOCAL lock_timeout = '10s';

DROP TRIGGER IF EXISTS followups_fill_fixer_machine ON wright.followups;
DROP FUNCTION IF EXISTS wright.followups_fill_fixer_machine();

ALTER TABLE wright.followups DROP CONSTRAINT IF EXISTS followups_handed_off_has_fixer;
ALTER TABLE wright.followups
    ADD CONSTRAINT followups_handed_off_has_fixer
    CHECK (state <> 'handed_off' OR (fixer_session IS NOT NULL AND fixer_machine_uuid IS NOT NULL))
    NOT VALID;
ALTER TABLE wright.followups VALIDATE CONSTRAINT followups_handed_off_has_fixer;

UPDATE wright.checks
   SET query = $query$
WITH stuck AS (
    SELECT 'followup'::text AS scope, f.id::text AS resource,
           jsonb_build_object('followup_id', f.id, 'kind', f.kind, 'check_name', f.check_name,
               'title', f.title, 'issue_number', f.issue_number, 'issue_url', f.issue_url,
               'attempts', f.attempts, 'fixer_machine', m.name,
               'fixer_machine_uuid', f.fixer_machine_uuid,
               'closed_reason', f.closed_reason, 'updated_at', f.updated_at) AS evidence
      FROM wright.followups f
      LEFT JOIN projects.machines m ON m.machine_uuid = f.fixer_machine_uuid
     WHERE f.state = 'stuck'
       AND f.updated_at >= now() - make_interval(days => ($1->>'window_days')::int)
     ORDER BY f.id DESC
     LIMIT 200
),
waiting AS (
    SELECT f.id, f.issue_number, f.filed_at
      FROM wright.followups f
      JOIN wright.followups_for_fixer w ON w.id = f.id
     WHERE f.filed_at < now() - make_interval(days => COALESCE(($1->>'waiting_days')::int, 3))
)
SELECT scope, resource, evidence FROM stuck
UNION ALL
SELECT 'followup', 'issues waiting for a fixer',
       jsonb_build_object('left_undone', count(*), 'oldest_filed_at', min(filed_at),
           'issues', jsonb_agg(issue_number ORDER BY filed_at),
           'last_hand_off_at', (SELECT max(handed_off_at) FROM wright.followups))
  FROM waiting
HAVING count(*) > 0
$query$,
       updated_at = now()
 WHERE name = 'wright_followups';

ALTER TABLE wright.followups DROP COLUMN IF EXISTS fixer_machine;
