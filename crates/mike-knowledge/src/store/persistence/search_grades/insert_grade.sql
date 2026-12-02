INSERT INTO memory.search_grades
       (event_id, candidates, used_references, plain_positions, reranked_positions,
        first_ten, turn_prompt, relevant_references, grader)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
ON CONFLICT (event_id) DO UPDATE
   SET graded_at = now(),
       candidates = EXCLUDED.candidates,
       used_references = EXCLUDED.used_references,
       plain_positions = EXCLUDED.plain_positions,
       reranked_positions = EXCLUDED.reranked_positions,
       first_ten = EXCLUDED.first_ten,
       turn_prompt = EXCLUDED.turn_prompt,
       relevant_references = EXCLUDED.relevant_references,
       grader = EXCLUDED.grader
 WHERE memory.search_grades.grader < EXCLUDED.grader
