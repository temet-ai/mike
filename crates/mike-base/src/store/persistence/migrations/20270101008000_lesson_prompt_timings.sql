CREATE TABLE IF NOT EXISTS decisions.lesson_prompt_timings (
    request_id uuid PRIMARY KEY,
    observed_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    session_uuid uuid,
    machine_uuid uuid,
    client text NOT NULL CHECK (client IN ('tether','mod','proxy','unknown')),
    server_outcome text CHECK (server_outcome IN ('ok','deadline','busy','invalid','cancelled','error')),
    server_us bigint CHECK (server_us >= 0),
    budget_ms integer CHECK (budget_ms BETWEEN 0 AND 500),
    phases_us jsonb,
    last_phase text,
    reason text,
    selected integer CHECK (selected >= 0),
    client_host text CHECK (length(client_host) BETWEEN 1 AND 255),
    received_at timestamptz,
    client_outcome text CHECK (client_outcome IN
        ('ok','deadline','busy','timeout','transport','http','decode','cancelled','late')),
    elapsed_ms integer CHECK (elapsed_ms >= 0),
    prompt_ms integer CHECK (prompt_ms >= elapsed_ms),
    offered integer CHECK (offered >= 0)
);

CREATE INDEX IF NOT EXISTS lesson_prompt_timings_observed
    ON decisions.lesson_prompt_timings (observed_at DESC);

CREATE OR REPLACE VIEW decisions.lesson_prompt_latency AS
SELECT t.*, coalesce(t.client_host,m.host_name,'unknown') AS machine,
       coalesce(t.client_outcome = 'ok' AND t.elapsed_ms <= 600
           AND t.server_outcome = 'ok',false) AS answered_in_time,
       coalesce(t.client_outcome = 'ok' AND t.prompt_ms <= 600
           AND t.server_outcome = 'ok',false) AS prompt_in_time
  FROM decisions.lesson_prompt_timings t
  LEFT JOIN projects.machines m USING (machine_uuid);
