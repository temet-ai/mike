WITH given AS MATERIALIZED (
    SELECT *
      FROM jsonb_to_recordset($1::jsonb) AS g(
           point text, variant text, axis text, item_key text, group_key text, session_id bigint,
           decided_at timestamptz, available_at timestamptz, features jsonb, target text,
           incumbent text, origins jsonb, ask_digest text, text jsonb, writer text, source text,
           source_version integer, source_key text)
), standing AS MATERIALIZED (
    SELECT g.*, made_from.rows AS made_from
      FROM given g
     CROSS JOIN LATERAL (
           SELECT coalesce(jsonb_agg(jsonb_strip_nulls(jsonb_build_object(
                                         'kind', o.kind, 'id', o.id,
                                         'digest', CASE WHEN o.is_read OR o.digest_now = 'here' THEN o.digest_now END))
                                     ORDER BY o.kind, o.id), '[]') AS rows,
                  coalesce(bool_and(o.digest_now IS NOT NULL AND o.is_unchanged), true) AS stand
             FROM (SELECT named.kind, named.id, now.digest AS digest_now,
                          bool_or(named.digest <> 'here') AS is_read,
                          bool_and(coalesce(named.digest IN ('here', now.digest), false)) AS is_unchanged
                     FROM (SELECT x.kind, x.id, x.digest
                             FROM jsonb_to_recordset(g.origins) AS x (kind text, id text, digest text)
                           UNION ALL
                           SELECT k[1], k[2], 'here'
                             FROM regexp_matches(
                                      g.item_key || '/' || g.source_key,
                                      '(?:^|/)(turn|lesson|session|request|tool_use|blind_check):([0-9]{1,18})(?=/|$)',
                                      'g') k) named
                    CROSS JOIN LATERAL (
                          SELECT decisions.learning_origin_now(named.kind, named.id) AS digest) now
                    GROUP BY named.kind, named.id, now.digest) o) made_from
     WHERE made_from.stand
       AND (g.session_id IS NULL OR decisions.learning_session_stands(g.session_id))
), newest AS (
    SELECT DISTINCT ON (e.point, e.variant, e.axis, e.item_key, e.source, e.source_version, e.source_key) e.*
      FROM standing g
      JOIN decisions.learning_examples e
        ON (e.point, e.variant, e.axis, e.item_key, e.source, e.source_version, e.source_key)
         = (g.point, g.variant, g.axis, g.item_key, g.source, g.source_version, g.source_key)
     ORDER BY e.point, e.variant, e.axis, e.item_key, e.source, e.source_version, e.source_key, e.revision DESC
), written AS (
    INSERT INTO decisions.learning_examples
           (point, variant, axis, item_key, group_key, session_id, decided_at, available_at,
            features, target, incumbent, origins, ask_digest, writer, source, source_version,
            source_key, revision)
    SELECT g.point, g.variant, g.axis, g.item_key, g.group_key, g.session_id, g.decided_at,
           g.available_at, g.features, g.target, g.incumbent, g.made_from, g.ask_digest, g.writer,
           g.source, g.source_version, g.source_key, coalesce(n.revision, 0) + 1
      FROM standing g
      LEFT JOIN newest n
        ON (n.point, n.variant, n.axis, n.item_key, n.source, n.source_version, n.source_key)
         = (g.point, g.variant, g.axis, g.item_key, g.source, g.source_version, g.source_key)
     WHERE n.id IS NULL
        OR n.withdrawn
        OR (n.group_key, n.session_id, n.decided_at, n.available_at, n.features, n.target,
            n.incumbent, n.origins, n.ask_digest, n.writer)
           IS DISTINCT FROM
           (g.group_key, g.session_id, g.decided_at, g.available_at, g.features, g.target,
            g.incumbent, g.made_from, g.ask_digest, g.writer)
    RETURNING id, point, variant, axis, item_key, source, source_version, source_key, revision
), lent AS (
    INSERT INTO decisions.learning_texts (example_id, ask, expires_at)
    SELECT w.id, g.text, g.decided_at + make_interval(days => $2)
      FROM written w
      JOIN standing g
        ON (w.point, w.variant, w.axis, w.item_key, w.source, w.source_version, w.source_key)
         = (g.point, g.variant, g.axis, g.item_key, g.source, g.source_version, g.source_key)
     WHERE g.text IS NOT NULL
       AND g.decided_at + make_interval(days => $2) > now()
)
SELECT count(*) FILTER (WHERE revision = 1), count(*) FILTER (WHERE revision > 1),
       (SELECT count(*) FROM given) - (SELECT count(*) FROM standing)
  FROM written
