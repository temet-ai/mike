WITH mine AS (
    SELECT id, check_name, scope, resource, state, opened_at, last_seen_at
      FROM wright.problems
     WHERE cause_id = $1::bigint
),
found AS (
    SELECT f.*
      FROM wright.findings f
      JOIN mine ON mine.id = f.problem_id
),
last AS (
    SELECT f.id, i.id AS run_id, i.created_at AS asked_at
      FROM found f
      JOIN wright.investigations i ON i.id = f.investigation_id
     ORDER BY f.id DESC
     LIMIT 1
),
linked AS (
    SELECT DISTINCT ON (fu.id)
           fu.id, fu.kind, fu.state, fu.issue_number, ff.title, ff.body
      FROM found f
      JOIN wright.followup_findings ff ON ff.finding_id = f.id
      JOIN wright.followups fu ON fu.id = ff.followup_id
     ORDER BY fu.id, (ff.title IS NULL), ff.finding_id DESC
),
unaccepted AS (
    SELECT i.id, i.created_at, i.state, i.end_reason, i.refused_output
      FROM wright.investigations i
      JOIN mine ON mine.id = i.problem_id
     WHERE i.mode = 'investigate'
       AND i.state IN ('failed', 'killed', 'reconciled')
       AND i.id > COALESCE((SELECT run_id FROM last), 0)
     ORDER BY i.id DESC
     LIMIT 10
),
parts AS (
    SELECT
    (SELECT to_jsonb(x)
       FROM (SELECT f.id, f.created_at, f.problem_id, f.symptom, f.suspected_cause, f.confirmed_cause,
                    f.cause_established, f.owning_part, f.kind, f.remedy, f.evidence
               FROM found f JOIN last USING (id)) x) AS last,
    (SELECT jsonb_agg(x ORDER BY x.id DESC)
       FROM (SELECT f.id, f.created_at, f.kind, f.cause_established,
                    left(COALESCE(f.confirmed_cause, f.suspected_cause), 300) AS cause
               FROM found f
              WHERE f.id < (SELECT id FROM last)
              ORDER BY f.id DESC
              LIMIT 20) x) AS earlier,
    (SELECT GREATEST(count(*) - 1, 0) FROM found) AS earlier_total,
    (SELECT jsonb_agg(x ORDER BY x.id)
       FROM (SELECT q.id, q.question, q.created_at
               FROM wright.open_questions q
               JOIN mine ON mine.id = q.problem_id
              WHERE q.answer IS NULL) x) AS questions,
    (SELECT jsonb_agg(x.text ORDER BY x.id DESC, x.n)
       FROM (SELECT f.id, r.text, r.n
               FROM found f
              CROSS JOIN LATERAL jsonb_array_elements_text(f.ruled_out) WITH ORDINALITY AS r(text, n)
              ORDER BY f.id DESC, r.n
              LIMIT 40) x) AS ruled_out,
    (SELECT jsonb_agg(x ORDER BY x.id DESC)
       FROM (SELECT r.id, r.finding_id, r.owning_part, r.state, left(r.reason, 300) AS reason, r.pr_url,
                    r.deployed_at, r.healthy_at,
                    r.state = 'ineffective'
                    OR COALESCE(b.opened_at > COALESCE(r.healthy_at, r.deployed_at), false) AS came_back
               FROM wright.repairs r
               JOIN mine ON mine.id = r.problem_id
               LEFT JOIN wright.episodes b ON b.problem_id = r.problem_id AND b.closed_at IS NULL
              ORDER BY r.id DESC
              LIMIT 20) x) AS repairs,
    (SELECT jsonb_agg(l ORDER BY l.id DESC)
       FROM linked l
      WHERE l.state IN ('open', 'filed', 'handed_off', 'batched', 'stuck')) AS followups,
    (SELECT jsonb_agg(x ORDER BY x.id DESC)
       FROM (SELECT b.id, b.kind, b.ref_id, b.state, b.created_at,
                    CASE WHEN b.kind = 'remedy' THEN left(b.summary, 250) END AS summary
               FROM wright.inbox b
              WHERE (b.problem_id IN (SELECT id FROM mine)
                     OR (b.kind = 'followup' AND b.ref_id IN (SELECT id FROM linked)))
                AND b.created_at > COALESCE((SELECT asked_at FROM last), '-infinity'::timestamptz)
              ORDER BY b.id DESC
              LIMIT 40) x) AS news,
    (SELECT jsonb_agg(jsonb_build_object('run', u.id, 'at', u.created_at, 'state', u.state,
                                         'why', left(u.end_reason, 300)) ORDER BY u.id DESC)
       FROM unaccepted u) AS attempts,
    (SELECT jsonb_build_object('run', u.id, 'why', u.end_reason, 'output', u.refused_output)
       FROM unaccepted u
      WHERE u.refused_output IS NOT NULL
      ORDER BY u.id DESC
      LIMIT 1) AS refused,
    (SELECT jsonb_agg(x ORDER BY x.observations DESC, x.id)
       FROM (SELECT m.id, m.check_name, m.scope, left(m.resource, 300) AS resource, m.opened_at,
                    m.last_seen_at, e.observations
               FROM mine m
               JOIN wright.episodes e ON e.problem_id = m.id AND e.closed_at IS NULL
              WHERE m.state = 'open'
              ORDER BY e.observations DESC, m.id
              LIMIT 25) x) AS problems,
    (SELECT count(*) FROM mine WHERE state = 'open') AS problems_total
)
SELECT $1::bigint AS cause_id, last, COALESCE(earlier, '[]') AS earlier, earlier_total,
       COALESCE(questions, '[]') AS questions, COALESCE(ruled_out, '[]') AS ruled_out,
       COALESCE(repairs, '[]') AS repairs, COALESCE(followups, '[]') AS followups,
       COALESCE(news, '[]') AS news, COALESCE(attempts, '[]') AS attempts, refused,
       COALESCE(problems, '[]') AS problems, problems_total
  FROM parts
