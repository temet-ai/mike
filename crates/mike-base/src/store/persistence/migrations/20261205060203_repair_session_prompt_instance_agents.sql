-- A session prompt row stamped with an agent instance carries that instance's agent
-- (temet-ai/mike#636). 20261205060202 moved instances to their own dispatches, so a row
-- stamped from a mispaired instance named the agent of the neighbouring dispatch.
SET LOCAL lock_timeout = '5s';

UPDATE system_prompts.session_prompts sp
   SET agent_id = i.agent_id
  FROM agents.instances i
 WHERE i.id = sp.instance_id
   AND sp.agent_id IS DISTINCT FROM i.agent_id;
