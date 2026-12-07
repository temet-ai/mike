-- #632: the LLM link stores (health, outage, usage-limit gate, provider backoff, decision breaker,
-- side-call link breakers and fallback window, reranker breaker), one row per machine and link, so a
-- link that was open stays open across a restart. Per machine: each machine has its own keys and
-- local models.
CREATE TABLE IF NOT EXISTS state.llm_links (
    machine_uuid uuid NOT NULL,
    link text NOT NULL CHECK (
        link IN ('steering', 'claude_cli', 'decisions', 'rerank', 'side_call_fallback')
        OR link LIKE 'role:%'
        OR link LIKE 'provider:%'
        OR link LIKE 'side_call:%'
    ),
    failures integer NOT NULL DEFAULT 0,
    failing_since timestamptz,
    announced boolean NOT NULL DEFAULT false,
    open_until timestamptz,
    cooldown_ms bigint,
    hold_until timestamptz,
    hold_wait_ms bigint,
    timeout_streak integer NOT NULL DEFAULT 0,
    recent_calls timestamptz[] NOT NULL DEFAULT '{}',
    last_failure jsonb,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (machine_uuid, link)
);
