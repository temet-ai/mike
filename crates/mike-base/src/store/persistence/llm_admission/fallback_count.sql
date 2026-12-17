WITH counted AS (
    SELECT created_at AS at FROM llm.call_admissions
     WHERE side_call_fallback AND created_at > now() - interval '1 hour'
    UNION ALL
    SELECT call.at FROM state.llm_links l
     CROSS JOIN LATERAL unnest(l.recent_calls) AS call(at)
     WHERE l.link = 'side_call_fallback' AND call.at > now() - interval '1 hour'
), blocking AS (
    SELECT at + interval '1 hour' AS free_at FROM counted ORDER BY at DESC OFFSET $1::bigint - 1 LIMIT 1
)
SELECT (SELECT count(*) FROM counted) AS "calls!",
       (SELECT free_at FROM blocking) AS "next_call_at?",
       (SELECT ceil(extract(epoch FROM free_at - now()))::int FROM blocking) AS "wait_secs?"
