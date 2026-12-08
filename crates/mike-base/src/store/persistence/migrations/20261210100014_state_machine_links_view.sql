-- #629: one condition per machine and LLM link, first match wins: logged_out, no_key or
-- unreachable (a capability the link needs is false in projects.machine_capabilities),
-- out_of_credit (an OpenRouter link on a machine whose key scope is out of credit in
-- state.openrouter_credit), usage_limited (the usage-limit gate's hold), breaker_open,
-- backing_off (a hold or a timeout streak), answering (no failures), unknown. A link is listed
-- when the machine has a state.llm_links row for it or a capability row the link needs.
CREATE OR REPLACE VIEW state.machine_links AS
WITH needs (link, capability) AS (
    VALUES ('provider:openrouter', 'key:openrouter'),
           ('decisions', 'key:openrouter'),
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
           WHEN k.link IN ('provider:openrouter', 'decisions')
                AND EXISTS (SELECT 1
                              FROM state.dependencies d
                              JOIN state.openrouter_credit c ON c.scope = d.scope
                             WHERE d.machine_uuid = k.machine_uuid
                               AND d.dependency = 'openrouter_credit'
                               AND c.condition = 'out_of_credit') THEN 'out_of_credit'
           WHEN l.hold_wait_ms IS NOT NULL AND l.hold_until > now() THEN 'usage_limited'
           WHEN l.open_until > now() THEN 'breaker_open'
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
