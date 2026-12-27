WITH given AS MATERIALIZED (
    SELECT g.ordinality AS nr, g.*
      FROM ROWS FROM (jsonb_to_recordset($1::jsonb) AS (
           point text, variant text, axis text, item_key text, group_key text, session_id bigint,
           decided_at timestamptz, available_at timestamptz, features jsonb, target text,
           incumbent text, origins jsonb, ask_digest text, text jsonb, writer text, source text,
           source_version integer, source_key text)) WITH ORDINALITY AS g
), origins_given AS MATERIALIZED (
    SELECT g.nr, o.kind, o.id, o.digest
      FROM given g
     CROSS JOIN LATERAL jsonb_to_recordset(g.origins) AS o (kind text, id text, digest text)
    UNION ALL
    SELECT g.nr, k[1], k[2], 'here'
      FROM given g
     CROSS JOIN LATERAL regexp_matches(
               g.item_key || '/' || g.source_key,
               '(?:^|/)(turn|lesson|session|request|tool_use|blind_check):([0-9]{1,18})(?=/|$)',
               'g') k
), origins_named AS MATERIALIZED (
    SELECT DISTINCT kind, id FROM origins_given
),
