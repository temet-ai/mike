SELECT (
    (SELECT count(*) FROM llm.call_admissions
      WHERE side_call_fallback AND created_at > now() - interval '1 hour')
    +
    (SELECT count(*) FROM state.llm_links l
      CROSS JOIN LATERAL unnest(l.recent_calls) AS call(at)
      WHERE l.link = 'side_call_fallback' AND call.at > now() - interval '1 hour')
)::bigint AS "calls!"
