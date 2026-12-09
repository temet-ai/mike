-- The x-claude-code-prompt-id header as a typed column (temet-ai/mike#637). Claude Code sends
-- the id of the operator prompt a request serves; an agent a Workflow script starts carries
-- the id of the prompt whose request made the Workflow call, for as long as it runs, so it
-- ties the agent to the turn that started it. A virtual generated column over the captured
-- headers: no table rewrite, and every captured row, old or new, has its value. Lookups
-- reach it through an indexed key first (a request id, or the session's Workflow calls).
SET LOCAL lock_timeout = '5s';

ALTER TABLE requests.requests
    ADD COLUMN IF NOT EXISTS claude_code_prompt_id text
    GENERATED ALWAYS AS (
        jsonb_path_query_first(
            request_headers,
            'strict $[*] ? (@[0] == "x-claude-code-prompt-id")[1]',
            '{}'::jsonb,
            true
        ) #>> '{}'
    ) VIRTUAL;

COMMENT ON COLUMN requests.requests.claude_code_prompt_id IS 'x-claude-code-prompt-id request header: the operator prompt the request serves; a Workflow-started agent carries its launching prompt''s id.';
