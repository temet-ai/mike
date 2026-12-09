-- #645: the location an agent file was found in. Empty for the user's ~/.claude/agents.
SET LOCAL lock_timeout = '5s';
ALTER TABLE agents.agents
    ADD COLUMN location_uuid uuid REFERENCES projects.locations (location_uuid) ON DELETE SET NULL;
