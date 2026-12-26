SELECT l.id
  FROM memory.lessons l
  JOIN memory.lesson_stages st ON st.id = l.stage_id AND st.code = 'raw'
  JOIN memory.worked_example_support proof ON proof.lesson_id = l.id
 WHERE proof.sessions >= $1
 ORDER BY l.id
