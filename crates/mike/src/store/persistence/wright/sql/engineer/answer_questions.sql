UPDATE wright.open_questions q
   SET answer = a.answer, answered_by = $2
  FROM unnest($3::bigint[], $4::text[]) AS a(id, answer),
       wright.problems asked,
       wright.problems mine
 WHERE q.id = a.id
   AND q.answer IS NULL
   AND asked.id = q.problem_id
   AND mine.id = $1
   AND (asked.id = mine.id OR asked.cause_id = mine.cause_id)
RETURNING q.id
