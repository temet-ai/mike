SELECT DISTINCT subject
  FROM wright.problems
 WHERE check_name = $1
   AND state = 'open'
   AND subject IS NOT NULL
 ORDER BY subject
