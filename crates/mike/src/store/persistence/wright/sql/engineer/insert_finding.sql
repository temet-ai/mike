WITH ended AS (
    UPDATE wright.investigations
       SET state = 'finished', ended_at = now(), exit_code = $10, end_reason = NULL
     WHERE id = $1 AND state IN ('starting', 'running')
    RETURNING id, problem_id, episode_id
),
cause AS (
    SELECT p.cause_id
      FROM ended
      JOIN wright.problems p ON p.id = ended.problem_id
),
before AS (
    SELECT max(f.id) AS id
      FROM wright.findings f
      JOIN wright.problems p ON p.id = f.problem_id
      JOIN cause ON cause.cause_id = p.cause_id
)
INSERT INTO wright.findings
       (investigation_id, problem_id, episode_id, symptom, suspected_cause, confirmed_cause,
        cause_established, owning_part, kind, remedy, evidence, ruled_out, cause_id, continues)
SELECT ended.id, ended.problem_id, ended.episode_id, $2, $3, $4, $5, $6, $7, $8, $9, $11,
       (SELECT cause_id FROM cause), (SELECT id FROM before)
  FROM ended
RETURNING id, problem_id
