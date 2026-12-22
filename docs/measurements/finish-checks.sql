\set ON_ERROR_STOP on
-- The finish checks counted over the captured requests, beside what the Improvement page shows.
-- It reads the text of every request in the window, so start with a short one. Read-only:
--   docker exec -i armitage-pg psql -U mike_adhoc -d claude_proxy -X -v days=7 < docs/measurements/finish-checks.sql
-- Weeks are the page's: seven days each, counted back from the end of today in UTC. The page is right
-- when checks = page_checks and finds = page_finds. The columns after them say where a difference
-- comes from: a check still running (still_open), one the session never answered (unanswered), a
-- closed turn the dossier has no facts for yet (without_facts), and a request that carries the
-- check's text but opened no turn, which is no check of its own (no_turn).
\if :{?days}
\else
\set days 7
\endif
BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout = '120s';
SET LOCAL lock_timeout = '2s';
SET LOCAL TIME ZONE 'UTC';

WITH span AS (
    SELECT date_trunc('day', now()) + interval '1 day' AS until
), asked AS (
    SELECT r.id, coalesce(t.created_at, r.created_at) AS at, t.id AS turn_id, t.closed_at,
           split_part(regexp_replace(said.answer, '^\s+', ''), E'\n', 1) AS first_line,
           f.operator_turn_id AS facts_id, f.finish_check
      FROM requests.requests r
      LEFT JOIN memory.operator_turns t ON t.start_request_id = r.id
      LEFT JOIN memory.turn_facts f ON f.operator_turn_id = t.id
      LEFT JOIN LATERAL (
           SELECT string_agg(b.content, E'\n\n' ORDER BY b.seq_ord) AS answer
             FROM requests.requests q
             JOIN requests.turn_origins o ON o.id = q.turn_origin_id
             JOIN responses.stream_blocks b ON b.request_id = q.id
             JOIN responses.stream_block_types bt ON bt.id = b.block_type_id
            WHERE q.operator_turn_id = t.id
              AND o.code NOT LIKE '%sidecar'
              AND bt.code = 'text'
              AND btrim(b.content) <> ''
            GROUP BY q.id
            ORDER BY q.id DESC
            LIMIT 1) said ON true
     WHERE r.created_at >= (SELECT until FROM span) - make_interval(days => :days)
       AND strpos(r.last_user_message, 'Check your work before you stop.') > 0
       AND r.last_user_message ~ 'Check your work before you stop\. This is what you were asked since the last check, word for word, oldest first:[ \t]*[\r\n0-9]'
), read AS (
    SELECT a.*, coalesce(first_line, '') <> '' AS answered,
           lower(first_line) ~ 'nothing was missing|nothing is missing|nothing''s missing|nothing missing' AS clean,
           ceil(extract(epoch FROM (span.until - a.at)) / 604800)::int - 1 AS weeks_ago, span.until
      FROM asked a CROSS JOIN span
)
SELECT (until - make_interval(days => 7 * (weeks_ago + 1)))::date AS week_start,
       count(*) FILTER (WHERE closed_at IS NOT NULL AND answered) AS checks,
       count(*) FILTER (WHERE closed_at IS NOT NULL AND answered AND NOT clean) AS finds,
       count(finish_check) AS page_checks,
       count(*) FILTER (WHERE finish_check = 'found') AS page_finds,
       count(*) FILTER (WHERE turn_id IS NOT NULL AND closed_at IS NULL) AS still_open,
       count(*) FILTER (WHERE closed_at IS NOT NULL AND NOT answered) AS unanswered,
       count(*) FILTER (WHERE closed_at IS NOT NULL AND facts_id IS NULL) AS without_facts,
       count(*) FILTER (WHERE turn_id IS NULL) AS no_turn
  FROM read
 GROUP BY 1
 ORDER BY 1;
COMMIT;
