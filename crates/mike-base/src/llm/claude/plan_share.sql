-- The largest share of the Claude plan's limits, 0 to 1, that the newest captured reply to the account
-- $1 reported, or to any account when $1 is NULL. Every reply to a session on the plan carries it. It
-- counts until the limit it speaks of starts over. The scan stops at the first reply that fits.
SELECT v.share AS "share!"
  FROM (SELECT id, response_headers
          FROM responses.responses
         ORDER BY id DESC
         LIMIT 2000) recent
 CROSS JOIN LATERAL (
       SELECT max(h ->> 1) FILTER (WHERE h ->> 0 = 'anthropic-organization-id') AS account,
              max(CASE WHEN h ->> 0 ~ '^anthropic-ratelimit-unified-(5h|7d)-utilization$'
                        AND h ->> 1 ~ '^[0-9]+(\.[0-9]+)?$'
                       THEN (h ->> 1)::float8 END) AS share,
              max(CASE WHEN h ->> 0 ~ '^anthropic-ratelimit-unified-(5h|7d)-reset$'
                        AND h ->> 1 ~ '^[0-9]+$'
                       THEN to_timestamp((h ->> 1)::float8) END) AS starts_over
         FROM jsonb_array_elements(CASE jsonb_typeof(recent.response_headers)
                                        WHEN 'array' THEN recent.response_headers
                                        ELSE '[]'::jsonb END) h) v
 WHERE v.share IS NOT NULL
   AND ($1::text IS NULL OR v.account = $1)
   AND (v.starts_over IS NULL OR v.starts_over > now())
 ORDER BY recent.id DESC
 LIMIT 1
