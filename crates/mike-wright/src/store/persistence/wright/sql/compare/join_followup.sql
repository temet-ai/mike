WITH pair AS (
    SELECT mine.id AS mine, other.id AS other
      FROM wright.findings f
      JOIN wright.followup_findings ff ON ff.finding_id = f.id AND ff.followup_id = $2::bigint
      JOIN wright.followups mine ON mine.id = ff.followup_id
      JOIN wright.followups other ON other.id = $3::bigint AND other.check_name = mine.check_name
     WHERE f.id = $1
       AND mine.id <> other.id
       AND mine.state = 'open' AND mine.issue_number IS NULL AND mine.created_at >= f.created_at
       AND other.state IN ('open', 'filed', 'handed_off', 'batched', 'stuck')
       FOR UPDATE OF mine, other
),
moved AS (
    INSERT INTO wright.followup_findings (followup_id, finding_id, title, body, created_at)
    SELECT pair.other, ff.finding_id, ff.title, ff.body, ff.created_at
      FROM pair
      JOIN wright.followup_findings ff ON ff.followup_id = pair.mine
    ON CONFLICT (followup_id, finding_id) DO NOTHING
)
DELETE FROM wright.followups fu
 USING pair
 WHERE fu.id = pair.mine
RETURNING fu.id
