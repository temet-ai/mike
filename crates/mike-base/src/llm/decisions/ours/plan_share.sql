-- The largest share of the Claude plan's limits that the newest captured reply reported, 0 to 1.
-- Every reply to a session on the plan carries it. Older than an hour it says nothing about now.
SELECT max((h ->> 1)::float8) AS "share?"
  FROM (SELECT response_headers
          FROM (SELECT id, response_headers, persisted_at
                  FROM responses.responses
                 ORDER BY id DESC
                 LIMIT 300) recent
         WHERE persisted_at > now() - interval '1 hour'
           AND jsonb_typeof(response_headers) = 'array'
           AND response_headers::text LIKE '%anthropic-ratelimit-unified-%-utilization%'
         ORDER BY id DESC
         LIMIT 1) newest
 CROSS JOIN LATERAL jsonb_array_elements(newest.response_headers) h
 WHERE h ->> 0 ~ '^anthropic-ratelimit-unified-(5h|7d)-utilization$'
   AND h ->> 1 ~ '^[0-9]+(\.[0-9]+)?$'
