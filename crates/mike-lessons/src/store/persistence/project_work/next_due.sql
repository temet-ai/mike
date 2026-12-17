SELECT min(greatest(
           CASE WHEN q.since < $2 THEN q.since
                ELSE coalesce($3::timestamptz, q.since + make_interval(secs => $4::float8)) END,
           q.refused_until, w.due_at,
           CASE WHEN w.expires_at > now()
                THEN least(w.expires_at, now() + interval '30 seconds') END))
  FROM state.project_lessons_waiting q
  LEFT JOIN state.project_work w ON w.project_id = q.project_id AND w.purpose = q.purpose
 WHERE q.purpose = $1 AND w.closed_at IS NULL
   AND q.refused_until IS DISTINCT FROM 'infinity'::timestamptz
