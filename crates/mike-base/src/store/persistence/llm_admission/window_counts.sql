SELECT role AS "role!",
       count(*) FILTER (WHERE created_at > now() - make_interval(secs => $2::double precision)) AS "rate!",
       count(*) FILTER (WHERE created_at > now() - make_interval(secs => $4::double precision)) AS "ceiling!"
  FROM llm.call_attempts
 WHERE limiter_scope = $1
   AND created_at > now() - make_interval(secs => $3::double precision)
 GROUP BY role
