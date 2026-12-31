SELECT id FROM (
    SELECT r.id, row_number() OVER (PARTITION BY r.point ORDER BY r.id DESC) AS newest
      FROM decisions.records r
     WHERE r.mode = 'on' AND r.created_at >= $1
) live
 WHERE newest <= $2
 UNION
SELECT unnest($3::bigint[])
 ORDER BY 1
