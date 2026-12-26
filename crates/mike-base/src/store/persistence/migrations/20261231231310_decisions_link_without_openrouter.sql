-- #1078: mike's own model answers every decision point (#720), so the link decisions needs no OpenRouter
-- key and no credit. Its condition comes from its own row in state.llm_links, which the breaker in
-- front of the model writes. That breaker stays open until the model answers again, so the link reads
-- breaker_open between its probes too. Every other link is as 20261211100014 wrote it.
SET LOCAL lock_timeout = '5s';

CREATE OR REPLACE VIEW state.machine_links AS
WITH needs (link, capability) AS (
    VALUES ('provider:openrouter', 'key:openrouter'),
           ('provider:claude', 'cli:claude'),
           ('claude_cli', 'cli:claude'),
           ('provider:codex', 'cli:codex'),
           ('provider:agy', 'cli:agy'),
           ('provider:local', 'endpoint:local_llm'),
           ('provider:local', 'key:local_llm'),
           ('rerank', 'endpoint:reranker')
)
SELECT k.machine_uuid,
       k.link,
       CASE
           WHEN cap.capability LIKE 'cli:%' THEN 'logged_out'
           WHEN cap.capability LIKE 'key:%' THEN 'no_key'
           WHEN cap.capability IS NOT NULL THEN 'unreachable'
           WHEN k.link = 'provider:openrouter'
                AND EXISTS (SELECT 1
                              FROM state.dependencies d
                              JOIN state.openrouter_credit c ON c.scope = d.scope
                             WHERE d.machine_uuid = k.machine_uuid
                               AND d.dependency = 'openrouter_credit'
                               AND c.condition = 'out_of_credit') THEN 'out_of_credit'
           WHEN l.hold_wait_ms IS NOT NULL AND l.hold_until > now() THEN 'usage_limited'
           WHEN l.open_until > now() OR k.link = 'decisions' AND l.open_until IS NOT NULL THEN 'breaker_open'
           WHEN l.hold_until > now() OR l.timeout_streak > 0 THEN 'backing_off'
           WHEN l.failures = 0 THEN 'answering'
           ELSE 'unknown'
       END AS condition,
       cap.capability AS failed_capability,
       cap.detail AS capability_detail,
       l.failures,
       l.failing_since,
       l.open_until,
       l.hold_until,
       l.timeout_streak,
       l.updated_at
  FROM (SELECT x.machine_uuid, x.link FROM state.llm_links x
        UNION
        SELECT c.machine_uuid, n.link
          FROM projects.machine_capabilities c
          JOIN needs n ON n.capability = c.capability) k
  LEFT JOIN state.llm_links l ON l.machine_uuid = k.machine_uuid AND l.link = k.link
  LEFT JOIN LATERAL (
       SELECT c.capability, c.detail
         FROM needs n
         JOIN projects.machine_capabilities c ON c.capability = n.capability
        WHERE n.link = k.link AND c.machine_uuid = k.machine_uuid AND NOT c.ok
        ORDER BY c.capability
        LIMIT 1
       ) cap ON true;
