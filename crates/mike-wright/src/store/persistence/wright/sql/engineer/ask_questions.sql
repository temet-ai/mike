INSERT INTO wright.open_questions (problem_id, finding_id, question)
SELECT $1, $2, q.question
  FROM unnest($3::text[]) WITH ORDINALITY AS q(question, n)
 ORDER BY q.n
