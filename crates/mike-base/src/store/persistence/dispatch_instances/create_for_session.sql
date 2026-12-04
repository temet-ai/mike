WITH linked AS (
    UPDATE agents.instances ai
       SET dispatch_id = p.dispatch_id,
           agent_id    = p.agent_id
      FROM agents.instance_dispatch_pairs p
     WHERE p.session_id = $1
       AND ai.id = p.instance_id
       AND ai.dispatch_id IS NULL
       AND NOT EXISTS (
           SELECT 1 FROM agents.instances holder WHERE holder.dispatch_id = p.dispatch_id
       )
    RETURNING ai.id, ai.agent_id, ai.first_request_id
),
stamped AS (
    UPDATE system_prompts.session_prompts sp
       SET instance_id = linked.id,
           agent_id    = linked.agent_id
      FROM linked
     WHERE (sp.instance_id = linked.id
            OR (sp.instance_id IS NULL AND sp.request_id = linked.first_request_id))
       AND (sp.instance_id IS NULL OR sp.agent_id IS DISTINCT FROM linked.agent_id)
    RETURNING sp.id
)
SELECT count(*) AS "created!" FROM linked
