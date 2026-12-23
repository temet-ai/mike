\set ON_ERROR_STOP on
-- How many stored turns still run one text block into the next (#879). Read-only, counts only:
--   docker exec -i armitage-pg psql -U mike_adhoc -d claude_proxy -X -v since='2026-12-23 09:00+00' < docs/measurements/turn-text-gaps.sql
-- `since` is the time of the deploy; without it the last day is read. A turn counts as run_together
-- when the end of one of its blocks and the start of the next stand in its stored text with nothing
-- between them, though neither has a space or a line break there. looks_run_together is the rough
-- count over the same turns: a small letter, a full stop and a capital in a row, which code such as
-- path.Join makes as well.
\if :{?since}
\else
SELECT now() - interval '1 day' AS since \gset
\endif
BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout = '120s';
SET LOCAL lock_timeout = '2s';

WITH closed AS MATERIALIZED (
    SELECT t.id, t.final_assistant_text AS stored
      FROM memory.operator_turns t
     WHERE t.closed_at >= :'since'::timestamptz
       AND t.final_assistant_text IS NOT NULL
), blocks AS (
    SELECT b.turn_id, b.content,
           lag(b.content) OVER (PARTITION BY b.turn_id ORDER BY b.request_id, b.seq_ord) AS before
      FROM memory.turn_text_blocks((SELECT array_agg(id) FROM closed)) b
     WHERE b.origin NOT LIKE '%sidecar'
), joined AS (
    SELECT DISTINCT b.turn_id
      FROM blocks b
      JOIN closed c ON c.id = b.turn_id
     WHERE b.before ~ '\S$'
       AND b.content ~ '^\S'
       AND strpos(c.stored, right(b.before, 40) || left(b.content, 40)) > 0
)
SELECT count(*) AS turns,
       count(j.turn_id) AS run_together,
       round(100.0 * count(j.turn_id) / nullif(count(*), 0), 2) AS run_together_percent,
       count(*) FILTER (WHERE c.stored ~ '[a-z][.!?][A-Z][a-z]') AS looks_run_together
  FROM closed c
  LEFT JOIN joined j ON j.turn_id = c.id;
COMMIT;
