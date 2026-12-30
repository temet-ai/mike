-- #1146: a prompt waited 600 ms for its lessons and mike took 500 of them, while the model that checks a
-- lesson needs about a second. A prompt now waits up to 2,500 ms and mike takes up to 2,400. The old check
-- would refuse the row of every such prompt, and the view would call its answer late.
SET LOCAL lock_timeout = '10s';

CREATE OR REPLACE VIEW decisions.lesson_prompt_latency AS
SELECT t.request_id, t.observed_at, t.session_uuid, t.machine_uuid, t.client, t.server_outcome,
       t.server_us, t.budget_ms, t.phases_us, t.last_phase, t.reason, t.selected, t.client_host,
       t.received_at, t.client_outcome, t.elapsed_ms, t.prompt_ms, t.offered, t.at_step,
       coalesce(t.client_host, m.host_name, 'unknown') AS machine,
       coalesce(t.client_outcome = 'ok' AND t.elapsed_ms <= 2500
           AND t.server_outcome = 'ok', false) AS answered_in_time,
       coalesce(t.client_outcome = 'ok' AND t.prompt_ms <= 2500
           AND t.server_outcome = 'ok', false) AS prompt_in_time
  FROM decisions.lesson_prompt_timings t
  LEFT JOIN projects.machines m USING (machine_uuid);

ALTER TABLE decisions.lesson_prompt_timings
    DROP CONSTRAINT IF EXISTS lesson_prompt_timings_budget_ms_check,
    ADD CONSTRAINT lesson_prompt_timings_budget_ms_check
        CHECK (budget_ms BETWEEN 0 AND 2500) NOT VALID;
ALTER TABLE decisions.lesson_prompt_timings
    VALIDATE CONSTRAINT lesson_prompt_timings_budget_ms_check;
