-- For each request that should start a turn ($1, opened by $2): the turn it hangs on now and the turn
-- start that ends the new one. A turn still open belongs to a running session, so its prompts wait
-- for a later run. A request that already starts a turn is left out, so running this again plans nothing.
WITH openers AS MATERIALIZED (
    SELECT r.id AS request_id, r.session_id, r.created_at, r.operator_turn_id AS from_turn_id, x.opened_by,
           (held.id IS NOT NULL AND held.closed_at IS NULL) AS waits
      FROM unnest($1::bigint[], $2::text[]) AS x(id, opened_by)
      JOIN requests.requests r ON r.id = x.id
      LEFT JOIN memory.operator_turns held ON held.id = r.operator_turn_id
     WHERE NOT EXISTS (SELECT 1 FROM memory.operator_turns t WHERE t.start_request_id = r.id)
), starts AS (
    SELECT t.session_id, t.start_request_id AS request_id
      FROM memory.operator_turns t
     WHERE t.session_id IN (SELECT session_id FROM openers)
    UNION
    SELECT session_id, request_id FROM openers WHERE NOT waits
), bounded AS (
    SELECT session_id, request_id,
           lead(request_id) OVER (PARTITION BY session_id ORDER BY request_id) AS next_start_id
      FROM starts
)
SELECT o.request_id AS "request_id!", o.session_id AS "session_id!", o.opened_by AS "opened_by!",
       o.from_turn_id AS "from_turn_id?", b.next_start_id AS "next_start_id?", o.waits AS "waits!"
  FROM openers o
  LEFT JOIN bounded b ON b.request_id = o.request_id AND NOT o.waits
 ORDER BY o.request_id
