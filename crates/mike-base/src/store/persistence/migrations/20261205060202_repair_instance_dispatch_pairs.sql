-- Re-pairs agent instances with their own dispatches (temet-ai/mike#636). Instances were
-- paired with dispatches by row order, so where a dispatch got a stand-in instance before its
-- worker's first request arrived, every later instance of the session took the next agent's
-- dispatch. On the capture database on 2026-12-04: 1,339 instances move to the dispatch whose
-- worker_producer_id is their agent id, 123 lose a dispatch that is provably another agent's,
-- and 1,701 stand-ins (no first request, no requests) are left with no dispatch and removed.
-- Instances whose dispatch has no worker_producer_id keep it: nothing says it is wrong.
SET LOCAL lock_timeout = '5s';

WITH pairs AS MATERIALIZED (
    SELECT dispatch_id, agent_id, instance_id FROM agents.instance_dispatch_pairs
), wanted AS (
    SELECT i.id,
           CASE WHEN own.instance_id IS NOT NULL THEN own.dispatch_id
                WHEN taken.instance_id IS NOT NULL THEN NULL
                WHEN current_dispatch.worker_producer_id IS DISTINCT FROM first_request.claude_code_agent_id
                 AND current_dispatch.worker_producer_id IS NOT NULL THEN NULL
                ELSE i.dispatch_id END AS dispatch_id,
           CASE WHEN own.instance_id IS NOT NULL THEN own.agent_id
                WHEN taken.instance_id IS NOT NULL THEN NULL
                WHEN current_dispatch.worker_producer_id IS DISTINCT FROM first_request.claude_code_agent_id
                 AND current_dispatch.worker_producer_id IS NOT NULL THEN NULL
                ELSE i.agent_id END AS agent_id
      FROM agents.instances i
      LEFT JOIN pairs own ON own.instance_id = i.id
      LEFT JOIN pairs taken ON taken.dispatch_id = i.dispatch_id AND taken.instance_id <> i.id
      LEFT JOIN agents.dispatches current_dispatch ON current_dispatch.id = i.dispatch_id
      LEFT JOIN requests.requests first_request ON first_request.id = i.first_request_id
)
UPDATE agents.instances i
   SET dispatch_id = w.dispatch_id,
       agent_id = w.agent_id
  FROM wanted w
 WHERE w.id = i.id
   AND (i.dispatch_id IS DISTINCT FROM w.dispatch_id OR i.agent_id IS DISTINCT FROM w.agent_id);

-- A stand-in that lost its dispatch has nothing left to say: no dispatch, no first request,
-- and nothing points at it.
DELETE FROM agents.instances stand_in
 WHERE stand_in.dispatch_id IS NULL
   AND stand_in.first_request_id IS NULL
   AND NOT EXISTS (SELECT 1 FROM requests.requests r WHERE r.agent_instance_id = stand_in.id)
   AND NOT EXISTS (SELECT 1 FROM system_prompts.session_prompts sp WHERE sp.instance_id = stand_in.id)
   AND NOT EXISTS (SELECT 1 FROM memory.lessons l WHERE l.agent_instance_id = stand_in.id);
