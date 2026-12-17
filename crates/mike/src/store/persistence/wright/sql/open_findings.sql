WITH f AS (
    SELECT * FROM unnest($3::text[], $4::text[], $5::jsonb[]) AS f(scope, resource, evidence)
),
p AS (
    INSERT INTO wright.problems AS pr (check_name, source, scope, resource, state, last_seen_at, statement, subject)
    SELECT $1, $2, f.scope, f.resource, 'open', now(),
           CASE WHEN f.scope = 'query' THEN f.evidence ->> 'query' END,
           f.evidence ->> 'subject'
      FROM f
    ON CONFLICT (check_name, scope, resource)
    DO UPDATE SET state = 'open', healthy_at = NULL, last_seen_at = now(),
                  statement = CASE WHEN EXCLUDED.statement IS NOT NULL
                                    AND EXCLUDED.statement IS DISTINCT FROM pr.statement
                                   THEN EXCLUDED.statement
                                   ELSE pr.statement END,
                  subject = COALESCE(EXCLUDED.subject, pr.subject)
    RETURNING id, scope, resource, (xmax = 0) AS inserted
),
seen AS (
    -- An observation is a pass that brings new evidence. A check that reads a window of past
    -- events reports the same row on every pass until its window ends; counting each of those
    -- passes ranked one failure as hundreds of sightings (temet-ai/mike#520).
    UPDATE wright.episodes e
       SET last_seen_at = now(), last_seen_run = $6,
           observations = e.observations
                          + CASE WHEN e.evidence IS DISTINCT FROM f.evidence THEN 1 ELSE 0 END,
           evidence = f.evidence
      FROM p JOIN f USING (scope, resource)
     WHERE e.problem_id = p.id AND e.closed_at IS NULL
    RETURNING e.problem_id
),
opened AS (
    INSERT INTO wright.episodes (problem_id, opened_by_run, last_seen_run, evidence)
    SELECT p.id, $6, $6, f.evidence
      FROM p JOIN f USING (scope, resource)
     WHERE NOT EXISTS (
         SELECT 1 FROM wright.episodes e WHERE e.problem_id = p.id AND e.closed_at IS NULL)
    RETURNING problem_id
)
SELECT (SELECT count(*) FROM opened o JOIN p ON p.id = o.problem_id WHERE p.inserted) AS opened,
       (SELECT count(*) FROM opened o JOIN p ON p.id = o.problem_id WHERE NOT p.inserted) AS recurred,
       (SELECT count(*) FROM seen) AS still_open
