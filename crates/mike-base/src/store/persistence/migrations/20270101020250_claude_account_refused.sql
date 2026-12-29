-- #1179: Claude can refuse the account a machine is signed in with (HTTP 401, 402 or 403: a plan that
-- ended, an unpaid bill) while `claude auth status` still reads signed in. The probe pass writes that as
-- the capability account:claude, the refusal itself is kept in state.llm_links under claude_account, and
-- the links that need the account read account_refused. A CLI that is signed out as well reads
-- logged_out first. Every other link is as 20261231231310 wrote it, with the same columns, so
-- state.mike_now is not rebuilt. The view is replaced before the tables are locked, in the readers' order.
SET LOCAL lock_timeout = '5s';

CREATE OR REPLACE VIEW state.machine_links AS
WITH needs (link, capability) AS (
    VALUES ('provider:openrouter', 'key:openrouter'),
           ('provider:claude', 'cli:claude'),
           ('provider:claude', 'account:claude'),
           ('claude_cli', 'cli:claude'),
           ('claude_cli', 'account:claude'),
           ('claude_account', 'cli:claude'),
           ('claude_account', 'account:claude'),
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
           WHEN cap.capability LIKE 'account:%' THEN 'account_refused'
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
        ORDER BY c.capability LIKE 'account:%', c.capability
        LIMIT 1
       ) cap ON true;

ALTER TABLE state.llm_links
    DROP CONSTRAINT IF EXISTS llm_links_link_check;
ALTER TABLE state.llm_links
    ADD CONSTRAINT llm_links_link_check CHECK (
        link IN ('steering', 'claude_cli', 'claude_account', 'decisions', 'rerank', 'side_call_fallback')
        OR link LIKE 'role:%'
        OR link LIKE 'provider:%'
        OR link LIKE 'side_call:%'
    ) NOT VALID;
ALTER TABLE state.llm_links VALIDATE CONSTRAINT llm_links_link_check;

ALTER TABLE projects.machine_capabilities
    DROP CONSTRAINT IF EXISTS machine_capabilities_capability_check;
ALTER TABLE projects.machine_capabilities
    ADD CONSTRAINT machine_capabilities_capability_check CHECK (
        capability LIKE 'setting:%'
        OR capability IN (
            'provider:openrouter', 'provider:claude', 'provider:codex', 'provider:local', 'provider:agy',
            'cli:claude', 'cli:codex', 'cli:agy', 'account:claude',
            'key:openrouter', 'key:local_llm',
            'endpoint:local_llm', 'endpoint:embedder', 'endpoint:reranker'
        )) NOT VALID;
ALTER TABLE projects.machine_capabilities VALIDATE CONSTRAINT machine_capabilities_capability_check;
