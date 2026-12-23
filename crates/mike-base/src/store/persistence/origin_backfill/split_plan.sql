-- For each request that should start a turn ($1, opened by $2): the session's newest turn before
-- it, whether that turn was still running, and where the new turn ends. A new turn cut out of a
-- running one ends with the next turn or where the running one ended. When that one had already
-- ended, or the main session was at work after its end (an abort), or an agent ended it with a request,
-- the new turn ends with the next turn or, when nothing came for $3, that long after its last
-- request, as the idle reap would have ended it. A prompt typed into a turn still open, or whose
-- new turn would not have ended yet, waits for a later run. $4 are the requests about to be re-
-- labelled as the main session's. A turn that an agent's request opened is no turn of the main
-- session and bounds nothing. A request that already starts a turn is left out, so running this
-- again plans nothing.
WITH openers AS MATERIALIZED (
    SELECT r.id AS request_id, r.session_id, r.created_at, x.opened_by,
           before.id AS before_turn_id, before.evidence_request_id AS before_evidence_id,
           CASE WHEN before.closed_at > r.created_at THEN before.closed_at END AS ran_until,
           (before.id IS NOT NULL AND before.closed_at IS NULL) AS waits,
           EXISTS (SELECT 1
                     FROM memory.operator_turns a
                    WHERE a.start_request_id = before.evidence_request_id
                      AND a.opened_by = 'agent') AS ended_by_an_agent
      FROM unnest($1::bigint[], $2::text[]) AS x(id, opened_by)
      JOIN requests.requests r ON r.id = x.id
      LEFT JOIN LATERAL (
           SELECT t.id, t.closed_at, t.outcome_evidence_request_id AS evidence_request_id
             FROM memory.operator_turns t
            WHERE t.session_id = r.session_id AND t.start_request_id < r.id
              AND t.opened_by IS DISTINCT FROM 'agent'
            ORDER BY t.start_request_id DESC
            LIMIT 1
      ) before ON TRUE
     WHERE NOT EXISTS (SELECT 1 FROM memory.operator_turns t WHERE t.start_request_id = r.id)
), starts AS (
    SELECT t.session_id, t.start_request_id AS request_id
      FROM memory.operator_turns t
     WHERE t.session_id IN (SELECT session_id FROM openers)
       AND t.opened_by IS DISTINCT FROM 'agent'
    UNION
    SELECT session_id, request_id FROM openers
), bounded AS (
    SELECT request_id,
           lead(request_id) OVER (PARTITION BY session_id ORDER BY request_id) AS next_start_id
      FROM starts
), ends AS (
    SELECT o.*, b.next_start_id, next_start.created_at AS next_at, run.on_time,
           least(CASE WHEN run.on_time THEN o.ran_until ELSE seen.last_at + $3::interval END,
                 next_start.created_at) AS closed_at
      FROM openers o
      JOIN bounded b ON b.request_id = o.request_id
      LEFT JOIN requests.requests next_start ON next_start.id = b.next_start_id
     CROSS JOIN LATERAL (
           SELECT max(greatest(r.created_at, r.completed_at)) AS last_at,
                  max(CASE WHEN status.code = 'error' THEN r.created_at
                           ELSE greatest(r.created_at, r.completed_at) END) FILTER (
                      WHERE r.id = ANY($4::bigint[])
                         OR (origin.code IN ('primary', 'primary_first')
                             AND r.claude_code_agent_id IS NULL)) AS last_main_at
             FROM requests.requests r
             JOIN requests.turn_origins origin ON origin.id = r.turn_origin_id
             JOIN requests.statuses status ON status.id = r.status_id
            WHERE r.session_id = o.session_id
              AND r.id >= o.request_id
              AND (b.next_start_id IS NULL OR r.id < b.next_start_id)
     ) seen
     CROSS JOIN LATERAL (
           SELECT NOT o.ended_by_an_agent
                  AND coalesce(o.ran_until >= coalesce(seen.last_main_at, o.created_at), FALSE)
                  AS on_time
     ) run
)
SELECT request_id AS "request_id!", session_id AS "session_id!", opened_by AS "opened_by!",
       before_turn_id AS "before_turn_id?", (ran_until IS NOT NULL) AS "cuts!",
       next_start_id AS "next_start_id?",
       greatest(closed_at, created_at) AS "closed_at!",
       CASE WHEN next_at <= closed_at THEN next_start_id
            WHEN on_time THEN before_evidence_id
       END AS "evidence_request_id?",
       (waits OR closed_at > now()) AS "waits!"
  FROM ends
 ORDER BY request_id
