-- #717: a lesson can also be given after a tool step, when the work reaches what it is about.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.supplied_items
    DROP CONSTRAINT IF EXISTS supplied_items_chosen_by_check,
    ADD CONSTRAINT supplied_items_chosen_by_check
        CHECK (chosen_by IN ('situation', 'text', 'step')) NOT VALID;
ALTER TABLE memory.supplied_items VALIDATE CONSTRAINT supplied_items_chosen_by_check;

COMMENT ON COLUMN memory.supplied_items.chosen_by IS
    'Lessons mike chose: situation when the lesson had enough judged supplies to be ranked by the session''s state, text when it was ranked by its match with the prompt, step when it was given after a tool step because the step is about what the lesson is about. NULL on cards, topics, standing lessons and rows older than the column.';

ALTER TABLE memory.lesson_supply_calls
    DROP CONSTRAINT IF EXISTS lesson_supply_calls_route_check,
    ADD CONSTRAINT lesson_supply_calls_route_check
        CHECK (route IN ('mod', 'proxy', 'step')) NOT VALID;
ALTER TABLE memory.lesson_supply_calls VALIDATE CONSTRAINT lesson_supply_calls_route_check;

ALTER TABLE decisions.lesson_prompt_timings
    ADD COLUMN IF NOT EXISTS at_step boolean NOT NULL DEFAULT false;

COMMENT ON COLUMN decisions.lesson_prompt_timings.at_step IS
    'The client asked after a tool step, not for a prompt. Such a call is short when nothing is near the step, so it is counted apart from prompts.';

DROP VIEW IF EXISTS decisions.lesson_prompt_latency;
CREATE VIEW decisions.lesson_prompt_latency AS
SELECT t.*, coalesce(t.client_host, m.host_name, 'unknown') AS machine,
       coalesce(t.client_outcome = 'ok' AND t.elapsed_ms <= 600
           AND t.server_outcome = 'ok', false) AS answered_in_time,
       coalesce(t.client_outcome = 'ok' AND t.prompt_ms <= 600
           AND t.server_outcome = 'ok', false) AS prompt_in_time
  FROM decisions.lesson_prompt_timings t
  LEFT JOIN projects.machines m USING (machine_uuid);
