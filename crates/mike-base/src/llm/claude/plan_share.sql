-- The fullest limit of the Claude plan, as the newest captured reply to the account $1 reported it, or
-- to any account when $1 is NULL: its share, 0 to 1, and when it starts over. Every reply to a session
-- on the plan carries both. A limit that has started over since says nothing any more. $2 is how many
-- replies to look back; the scan stops at the first one that fits.
SELECT v.share AS "share!", v.starts_over AS "starts_over?"
  FROM (SELECT id, response_headers
          FROM responses.responses
         ORDER BY id DESC
         LIMIT $2) recent
 CROSS JOIN LATERAL (
       SELECT max(h ->> 1) FILTER (WHERE h ->> 0 = 'anthropic-organization-id') AS account,
              max(h ->> 1) FILTER (WHERE h ->> 0 = 'anthropic-ratelimit-unified-5h-utilization') AS hours_used,
              max(h ->> 1) FILTER (WHERE h ->> 0 = 'anthropic-ratelimit-unified-5h-reset') AS hours_over,
              max(h ->> 1) FILTER (WHERE h ->> 0 = 'anthropic-ratelimit-unified-7d-utilization') AS week_used,
              max(h ->> 1) FILTER (WHERE h ->> 0 = 'anthropic-ratelimit-unified-7d-reset') AS week_over
         FROM jsonb_array_elements(CASE jsonb_typeof(recent.response_headers)
                                        WHEN 'array' THEN recent.response_headers
                                        ELSE '[]'::jsonb END) h) told
 CROSS JOIN LATERAL (VALUES (told.hours_used, told.hours_over), (told.week_used, told.week_over)) raw (used, over_at)
 CROSS JOIN LATERAL (
       SELECT CASE WHEN raw.used ~ '^[0-9]+(\.[0-9]+)?$' THEN raw.used::float8 END AS share,
              CASE WHEN raw.over_at ~ '^[0-9]+$' THEN to_timestamp(raw.over_at::float8) END AS starts_over) v
 WHERE v.share IS NOT NULL
   AND ($1::text IS NULL OR told.account = $1)
   AND (v.starts_over IS NULL OR v.starts_over > now())
 ORDER BY recent.id DESC, v.share DESC
 LIMIT 1
