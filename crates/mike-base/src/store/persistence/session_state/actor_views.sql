SELECT s.id AS session_id,
       s.session_uuid,
       s.kind,
       s.kind_rule,
       s.launcher,
       s.launched_for,
       l.lifecycle,
       l.last_active_at,
       l.ended_at,
       coalesce(c.calls, 0) AS calls_24h
  FROM unnest($1::bigint[]) AS ids(id)
  JOIN sessions.sessions s ON s.id = ids.id
  JOIN sessions.session_lifecycle l ON l.session_id = s.id
  LEFT JOIN LATERAL (
        SELECT count(*) AS calls
          FROM llm.call_attempts c
         WHERE c.session_id = s.id
           AND c.created_at > now() - interval '24 hours'
           AND (c.actor IS NULL OR c.actor <> ALL($2::text[]))
       ) c ON true
