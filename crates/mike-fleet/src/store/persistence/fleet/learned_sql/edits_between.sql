SELECT DISTINCT p.place AS "place!", t.path
  FROM unnest($1::text[], $2::timestamptz[], $3::timestamptz[])
       WITH ORDINALITY AS p(run_id, from_at, to_at, place)
  JOIN launch.tree_changes t
    ON t.run_id = p.run_id
   AND t.seen_at > p.from_at
   AND t.seen_at <= p.to_at
