-- Wright's scoped checks and continued causes (temet-ai/mike#781). Read-only. Run it as mike_adhoc
-- against the capture database:
--   psql -U mike_adhoc -d claude_proxy -X -v from='2026-12-18 12:00+00' -v to='2026-12-19 12:00+00' -f wright-causes.sql
-- from and to default to the last 24 hours. -v blocks=1 runs one block; the default is 12345.
-- Block 1 is the proof with Wright off: the inputs must not be 0 and every count of work must be.
-- Block 2 is the size of what an investigation is given, for each cause waiting now. It calls no model.
-- Blocks 3 to 5 need Wright on. Parts that read columns of migration 20261231211000 are left out,
-- with a line that says so, on a database that does not have it yet.
SET default_transaction_read_only = on;
SET statement_timeout = '60s';
\if :{?from}
\else
  SELECT now() - interval '24 hours' AS "from" \gset
\endif
\if :{?to}
\else
  SELECT now() AS "to" \gset
\endif
\if :{?blocks}
\else
  \set blocks 12345
\endif
SELECT :'blocks' LIKE '%1%' AS b1, :'blocks' LIKE '%2%' AS b2, :'blocks' LIKE '%3%' AS b3,
       :'blocks' LIKE '%4%' AS b4, :'blocks' LIKE '%5%' AS b5,
       to_regclass('wright.provider_threads') IS NOT NULL AS continues \gset
\echo window :from to :to

\if :b1
\echo
\echo '== 1. Wright off: the switch, then inputs beside work'
SELECT c.changed_at AS switched_at, c.new_value AS switched_to,
       date_trunc('second', :'to'::timestamptz - c.changed_at) AS before_the_window_ends
  FROM config.change_log c
 WHERE c.subject_kind = 'toggle' AND c.subject_key = 'wright'
 ORDER BY c.id DESC
 LIMIT 1;

SELECT COALESCE(m.name, b.machine_uuid::text) AS machine,
       count(*) AS boots,
       count(*) FILTER (WHERE b.started_at >= :'from'::timestamptz) AS restarts,
       min(b.migration_version) AS oldest_migration,
       string_agg(DISTINCT left(b.build_sha, 9), ', ') AS builds,
       max(b.heartbeat_at) AS last_heartbeat
  FROM state.boots b
  LEFT JOIN projects.machines m ON m.machine_uuid = b.machine_uuid
 WHERE b.started_at < :'to'::timestamptz
   AND COALESCE(b.stopped_at, b.heartbeat_at, b.started_at) >= :'from'::timestamptz
 GROUP BY 1
 ORDER BY 1;

SELECT part, what, rows
  FROM (
    SELECT 1 AS n, 'input' AS part, 'failed requests' AS what, count(*) AS rows
      FROM requests.errors
     WHERE created_at >= :'from'::timestamptz AND created_at < :'to'::timestamptz
       AND message <> 'client cancelled'
    UNION ALL
    SELECT 2, 'input', 'machine restarts', count(*)
      FROM state.boots
     WHERE started_at >= :'from'::timestamptz AND started_at < :'to'::timestamptz
    UNION ALL
    SELECT 3, 'work', 'check runs', count(*)
      FROM wright.check_runs
     WHERE started_at >= :'from'::timestamptz AND started_at < :'to'::timestamptz
    UNION ALL
    SELECT 4, 'work', 'engineer runs: ' || modes.mode, count(i.id)
      FROM unnest(ARRAY['investigate', 'compare', 'answer', 'repair']) AS modes(mode)
      LEFT JOIN wright.investigations i
        ON i.mode = modes.mode
       AND i.created_at >= :'from'::timestamptz AND i.created_at < :'to'::timestamptz
     GROUP BY modes.mode
    UNION ALL
    SELECT 5, 'work', 'answers', count(*)
      FROM wright.messages
     WHERE author = 'wright'
       AND created_at >= :'from'::timestamptz AND created_at < :'to'::timestamptz
    UNION ALL
    SELECT 6, 'work', 'known fixes', count(*)
      FROM wright.actions
     WHERE created_at >= :'from'::timestamptz AND created_at < :'to'::timestamptz
    UNION ALL
    SELECT 7, 'work', 'repairs', count(*)
      FROM wright.repairs
     WHERE created_at >= :'from'::timestamptz AND created_at < :'to'::timestamptz
    UNION ALL
    SELECT 8, 'work', 'wright_engineer sessions', count(*)
      FROM sessions.sessions
     WHERE kind = 'wright_engineer'
       AND first_seen >= :'from'::timestamptz AND first_seen < :'to'::timestamptz
    UNION ALL
    SELECT 9, 'work', 'log-grouping decisions', count(*)
      FROM decisions.records
     WHERE point IN ('log_group', 'log_group_v2')
       AND created_at >= :'from'::timestamptz AND created_at < :'to'::timestamptz
  ) counted
 ORDER BY n, what;
\endif

\if :b2
\echo
\echo '== 2. What an investigation of each waiting cause is given, in bytes of indented JSON, without the brief'
\echo '   before: the problem and its episode, the follow-ups and unread news of the whole check, 50 causes in full'
\echo '   after:  the problem and its episode, the open problems of the cause, its record (at most 16,000), question files'
\if :continues
  \set questions 'SELECT p.cause_id, sum(octet_length(q.question) + 95) AS bytes, sum(octet_length(q.question) + 95) FILTER (WHERE q.place > 10) AS in_files FROM (SELECT o.*, row_number() OVER (PARTITION BY w.cause_id ORDER BY o.id) AS place FROM wright.open_questions o JOIN wright.problems w ON w.id = o.problem_id WHERE o.answer IS NULL) q JOIN wright.problems p ON p.id = q.problem_id GROUP BY 1'
  \set own_words 'ff.title, ff.body'
  \set ruled_out 'octet_length(jsonb_pretty(f.ruled_out))'
\else
  \set questions 'SELECT NULL::bigint AS cause_id, 0::bigint AS bytes, 0::bigint AS in_files WHERE false'
  \set own_words 'NULL::text AS title, NULL::text AS body'
  \set ruled_out 0
\endif
WITH waiting AS (
    SELECT q.*
      FROM wright.cause_queue q
     WHERE q.finding_id IS NULL AND q.followup_id IS NULL AND NOT q.remedied
),
listed AS (
    SELECT sum(octet_length(jsonb_pretty(to_jsonb(c)))) AS bytes
      FROM (SELECT * FROM wright.cause_queue ORDER BY pinned DESC, rank_priority DESC, cause_id LIMIT 50) c
),
own AS (
    SELECT w.cause_id,
           octet_length(jsonb_pretty(to_jsonb(p) - 'statement')) + octet_length(jsonb_pretty(to_jsonb(e))) AS bytes
      FROM waiting w
      JOIN wright.problems p ON p.id = w.problem_id
      JOIN wright.episodes e ON e.id = w.episode_id
),
check_followups AS (
    SELECT check_name, sum(bytes) AS bytes
      FROM (SELECT check_name, octet_length(title) + octet_length(body) + 220 AS bytes,
                   row_number() OVER (PARTITION BY check_name ORDER BY id DESC) AS place
              FROM wright.followups
             WHERE state IN ('open', 'filed', 'handed_off', 'batched', 'stuck')) live
     WHERE place <= 20
     GROUP BY check_name
),
check_news AS (
    SELECT check_name, sum(bytes) AS bytes
      FROM (SELECT check_name, octet_length(jsonb_pretty(to_jsonb(b))) AS bytes,
                   row_number() OVER (PARTITION BY check_name ORDER BY id DESC) AS place
              FROM wright.inbox b
             WHERE read_at IS NULL) unread
     WHERE place <= 50
     GROUP BY check_name
),
found AS (
    SELECT p.cause_id AS cause, f.*, row_number() OVER (PARTITION BY p.cause_id ORDER BY f.id DESC) AS place
      FROM wright.findings f
      JOIN wright.problems p ON p.id = f.problem_id
),
last AS (
    SELECT f.cause AS cause_id, f.id, i.created_at AS asked_at, :ruled_out AS ruled_out,
           LEAST(octet_length(f.symptom), 700) + LEAST(octet_length(f.suspected_cause), 700)
           + LEAST(octet_length(COALESCE(f.confirmed_cause, '')), 1100) + LEAST(octet_length(f.remedy), 1100)
           + LEAST(octet_length(jsonb_pretty(f.evidence)), 900) + 450 AS bytes
      FROM (SELECT * FROM found WHERE place = 1) f
      JOIN wright.investigations i ON i.id = f.investigation_id
),
earlier AS (
    SELECT cause AS cause_id, LEAST(sum(LEAST(octet_length(COALESCE(confirmed_cause, suspected_cause)), 300) + 170), 900) AS bytes
      FROM found WHERE place BETWEEN 2 AND 21 GROUP BY 1
),
repaired AS (
    SELECT p.cause_id, LEAST(sum(LEAST(octet_length(COALESCE(r.reason, '')), 300) + 330), 1300) AS bytes
      FROM wright.repairs r JOIN wright.problems p ON p.id = r.problem_id GROUP BY 1
),
links AS (
    SELECT DISTINCT ON (f.cause, fu.id) f.cause AS cause_id, fu.id, fu.state, words.title, words.body
      FROM found f
      JOIN wright.followup_findings ff ON ff.finding_id = f.id
      JOIN wright.followups fu ON fu.id = ff.followup_id
     CROSS JOIN LATERAL (SELECT :own_words) words
     ORDER BY f.cause, fu.id, f.id DESC
),
followed AS (
    SELECT cause_id,
           LEAST(sum(COALESCE(octet_length(title), 0) + LEAST(COALESCE(octet_length(body), 0), 160) + 130), 1100) AS bytes
      FROM links WHERE state IN ('open', 'filed', 'handed_off', 'batched', 'stuck') GROUP BY 1
),
news AS (
    SELECT n.cause_id, LEAST(sum(n.bytes), 1000) AS bytes
      FROM (SELECT p.cause_id, b.id,
                   CASE WHEN b.kind = 'remedy' THEN LEAST(octet_length(b.summary), 250) ELSE 4 END + 170 AS bytes,
                   b.created_at
              FROM wright.inbox b JOIN wright.problems p ON p.id = b.problem_id
            UNION
            SELECT l.cause_id, b.id, 174, b.created_at
              FROM wright.inbox b JOIN links l ON b.kind = 'followup' AND b.ref_id = l.id) n
      LEFT JOIN last ON last.cause_id = n.cause_id
     WHERE n.created_at > COALESCE(last.asked_at, '-infinity')
     GROUP BY 1
),
members AS (
    SELECT cause_id, sum(bytes) AS bytes
      FROM (SELECT cause_id, LEAST(octet_length(resource), 300) + 330 AS bytes,
                   row_number() OVER (PARTITION BY cause_id ORDER BY id) AS place
              FROM wright.problems WHERE state = 'open') p
     WHERE place <= 25 GROUP BY 1
),
asked AS (:questions),
sizes AS (
    SELECT w.cause_id, w.check_name, last.id IS NOT NULL AS has_a_finding,
           own.bytes + COALESCE(cf.bytes, 0) + COALESCE(cn.bytes, 0) + listed.bytes AS before,
           own.bytes + COALESCE(m.bytes, 0) + 700
           + LEAST(250 + COALESCE(last.bytes, 0) + LEAST(COALESCE(last.ruled_out, 0), 1900)
                   + COALESCE(e.bytes, 0) + COALESCE(r.bytes, 0) + COALESCE(fo.bytes, 0)
                   + COALESCE(n.bytes, 0) + COALESCE(a.bytes, 0) - COALESCE(a.in_files, 0), 16000)
           + COALESCE(a.in_files, 0) AS after,
           own.bytes AS own_evidence
      FROM waiting w
      JOIN own USING (cause_id)
     CROSS JOIN listed
      LEFT JOIN check_followups cf ON cf.check_name = w.check_name
      LEFT JOIN check_news cn ON cn.check_name = w.check_name
      LEFT JOIN members m ON m.cause_id = w.cause_id
      LEFT JOIN last ON last.cause_id = w.cause_id
      LEFT JOIN earlier e ON e.cause_id = w.cause_id
      LEFT JOIN repaired r ON r.cause_id = w.cause_id
      LEFT JOIN followed fo ON fo.cause_id = w.cause_id
      LEFT JOIN news n ON n.cause_id = w.cause_id
      LEFT JOIN asked a ON a.cause_id = w.cause_id
)
SELECT CASE WHEN GROUPING(has_a_finding) = 1 THEN 'all'
            WHEN has_a_finding THEN 'with an earlier finding'
            ELSE 'never investigated' END AS causes,
       count(*) AS waiting,
       round(avg(own_evidence)) AS own_evidence,
       round(avg(before)) AS before_mean, max(before) AS before_max,
       round(avg(after)) AS after_mean, max(after) AS after_max,
       round(100 * avg(after)::numeric / avg(before), 1) AS after_percent
  FROM sizes
 GROUP BY GROUPING SETS ((has_a_finding), ())
 ORDER BY has_a_finding NULLS LAST;
\endif

\if :b3
\echo
\echo '== 3. From a failed request to its check, in seconds (before this change: median 124 to 144, 95th percentile about 273)'
SELECT count(*) AS failed_requests, count(next.waited) AS checked,
       round(percentile_cont(0.5) WITHIN GROUP (ORDER BY next.waited)::numeric) AS median,
       round(percentile_cont(0.95) WITHIN GROUP (ORDER BY next.waited)::numeric) AS p95
  FROM requests.errors e
  LEFT JOIN LATERAL (
      SELECT extract(epoch FROM r.started_at - e.created_at) AS waited
        FROM wright.check_runs r
       WHERE r.check_name = 'request_failures' AND r.started_at >= e.created_at
       ORDER BY r.started_at
       LIMIT 1) next ON next.waited < 3700
 WHERE e.message <> 'client cancelled'
   AND e.created_at >= :'from'::timestamptz AND e.created_at < :'to'::timestamptz;

\echo 'runs a day of the two checks that left the five-minute pass (before: 288 each)'
SELECT check_name, count(*) AS runs,
       round(count(*) / (extract(epoch FROM :'to'::timestamptz - :'from'::timestamptz) / 86400)::numeric, 1) AS a_day
  FROM wright.check_runs
 WHERE check_name IN ('request_failures', 'lease_without_live_holder')
   AND started_at >= :'from'::timestamptz AND started_at < :'to'::timestamptz
 GROUP BY 1 ORDER BY 1;
\if :continues
\echo 'from the change to its check, and checks run for one wake'
WITH woken AS (
    SELECT topic, r.*, extract(epoch FROM r.started_at - r.woken_at) AS waited
      FROM wright.check_runs r
     CROSS JOIN LATERAL unnest(r.woken_by) AS t(topic)
     WHERE r.started_at >= :'from'::timestamptz AND r.started_at < :'to'::timestamptz
),
wakes AS (
    SELECT topic, woken_at, count(*) AS runs, count(*) FILTER (WHERE subject IS NOT NULL) AS narrowed
      FROM woken GROUP BY 1, 2
)
SELECT w.topic, count(DISTINCT w.woken_at) AS wakes,
       round(percentile_cont(0.5) WITHIN GROUP (ORDER BY w.waited)::numeric) AS median_secs,
       round(percentile_cont(0.95) WITHIN GROUP (ORDER BY w.waited)::numeric) AS p95_secs,
       k.runs_per_wake, k.narrowed_per_wake, k.whole_per_wake
  FROM woken w
  JOIN (SELECT topic, round(avg(runs), 1) AS runs_per_wake, round(avg(narrowed), 1) AS narrowed_per_wake,
               round(avg(runs - narrowed), 1) AS whole_per_wake
          FROM wakes GROUP BY 1) k ON k.topic = w.topic
 GROUP BY w.topic, k.runs_per_wake, k.narrowed_per_wake, k.whole_per_wake
 ORDER BY w.topic;
\else
\echo 'skipped: which change woke a check is not recorded before migration 20261231211000'
\endif
\endif

\if :b4
\echo
\echo '== 4. First and repeat investigations: means, by the cause a problem belongs to now'
\echo '   cost is Claude Code''s estimate at list price in US dollars; the engineer uses a subscription, so no run is billed'
\if :continues
  \set spent 'i.input_bytes, i.cost_usd, i.resumed_from IS NOT NULL AS continued, i.compares'
\else
  \echo '   skipped: input size, cost and continued runs are not recorded before migration 20261231211000'
  \set spent 'NULL::bigint AS input_bytes, NULL::float8 AS cost_usd, false AS continued, NULL::bigint AS compares'
\endif
WITH runs AS (
    SELECT i.id, i.mode, i.state, i.session_uuid, i.created_at, i.ended_at, p.cause_id, :spent
      FROM wright.investigations i
      LEFT JOIN wright.problems p ON p.id = i.problem_id
     WHERE i.ended_at IS NOT NULL
),
placed AS (
    SELECT r.*, row_number() OVER (PARTITION BY r.cause_id ORDER BY r.id) AS place
      FROM runs r
     WHERE r.mode = 'investigate' AND r.state = 'finished' AND r.cause_id IS NOT NULL
),
named AS (
    SELECT CASE WHEN place = 1 THEN 'first'
                WHEN continued THEN 'repeat, conversation continued'
                ELSE 'repeat, from the record' END AS run, *
      FROM placed
    UNION ALL
    SELECT 'comparison', r.*, NULL FROM runs r WHERE r.mode = 'compare' AND r.state = 'finished'
),
cached AS (
    SELECT n.id, sum(a.cache_read_input_tokens) AS cached,
           sum(COALESCE(a.input_tokens, 0) + COALESCE(a.cache_creation_input_tokens, 0)) AS uncached,
           sum(a.output_tokens) AS output
      FROM named n
      JOIN sessions.sessions s ON s.session_uuid = n.session_uuid
      JOIN requests.requests q ON q.session_id = s.id
      JOIN responses.responses a ON a.request_id = q.id
     WHERE n.created_at >= :'from'::timestamptz AND n.created_at < :'to'::timestamptz
     GROUP BY n.id
)
SELECT n.run, count(*) AS runs,
       round(avg(n.input_bytes)) AS input_bytes,
       round(avg(c.uncached)) AS uncached_tokens,
       round(avg(c.cached)) AS cached_tokens,
       round(avg(c.output)) AS output_tokens,
       round(avg(n.cost_usd)::numeric, 2) AS cost_usd,
       count(n.cost_usd) AS cost_known,
       round(avg(extract(epoch FROM n.ended_at - n.created_at) / 60)::numeric, 1) AS minutes
  FROM named n
  LEFT JOIN cached c USING (id)
 WHERE n.created_at >= :'from'::timestamptz AND n.created_at < :'to'::timestamptz
 GROUP BY n.run
 ORDER BY n.run;

\echo 'how the runs of the window ended'
SELECT mode, state, count(*) AS runs, sum(tokens) AS uncached_and_output_tokens
  FROM wright.investigations
 WHERE created_at >= :'from'::timestamptz AND created_at < :'to'::timestamptz
 GROUP BY 1, 2 ORDER BY 1, 2;
\endif

\if :b5
\echo
\echo '== 5. Causes with a deployed repair, and those that came back more than six hours later (before this change: 18 of 50)'
WITH repaired AS (
    SELECT p.cause_id, r.id, r.deployed_at,
           EXISTS (SELECT 1
                     FROM wright.problems same
                     JOIN wright.episodes e ON e.problem_id = same.id
                    WHERE same.cause_id = p.cause_id
                      AND e.opened_at > r.deployed_at + interval '6 hours') AS came_back
      FROM wright.repairs r
      JOIN wright.problems p ON p.id = r.problem_id
     WHERE r.deployed_at >= :'from'::timestamptz AND r.deployed_at < :'to'::timestamptz
       AND p.cause_id IS NOT NULL
)
SELECT count(DISTINCT cause_id) AS causes_repaired,
       count(DISTINCT cause_id) FILTER (WHERE came_back) AS came_back
  FROM repaired;

\echo 'one cause from its finding through its repair to the later check (the newest with a settled repair)'
WITH chosen AS (
    SELECT r.*, p.cause_id, p.check_name
      FROM wright.repairs r
      JOIN wright.problems p ON p.id = r.problem_id
     WHERE r.state IN ('healthy', 'ineffective')
       AND r.created_at >= :'from'::timestamptz AND r.created_at < :'to'::timestamptz
     ORDER BY r.id DESC
     LIMIT 1
)
SELECT steps.at, steps.step, steps.what
  FROM chosen c
 CROSS JOIN LATERAL (
     SELECT f.created_at AS at, 'finding ' || f.id AS step,
            left(COALESCE(f.confirmed_cause, f.suspected_cause), 160) AS what
       FROM wright.findings f WHERE f.id = c.finding_id
     UNION ALL
     SELECT c.created_at, 'repair ' || c.id, 'started on ' || c.owning_part
     UNION ALL
     SELECT c.deployed_at, 'repair ' || c.id, 'deployed'
     UNION ALL
     (SELECT k.finished_at, 'check run ' || k.id, c.check_name || ': ' || k.outcome
        FROM wright.check_runs k
       WHERE k.check_name = c.check_name AND k.finished_at > c.deployed_at AND k.outcome <> 'unknown'
       ORDER BY k.finished_at
       LIMIT 1)
     UNION ALL
     SELECT COALESCE(c.healthy_at, c.updated_at), 'repair ' || c.id,
            c.state || COALESCE(': ' || left(c.reason, 160), '')
 ) steps
 ORDER BY steps.at;
\endif
