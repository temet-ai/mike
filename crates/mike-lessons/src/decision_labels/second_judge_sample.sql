-- A random pick from the calls since $3, so the sample stands for the point's calls and not for its
-- busiest hour. $4 is how many to take, $5 the calls that are not to be drawn again. The pick comes
-- back in random order too: whoever stops halfway has asked about a random part of it. A call that
-- Claude answered is not drawn, because Claude would be checking itself. Nor is a call of a session
-- that a program drives: its prompts say nothing about the operator. A turn that is left out is not sent
-- to anybody.
SELECT r.id AS "id!", r.state AS "state!", r.questions AS "questions!", r.answers AS "answers!",
       r.thresholds AS "thresholds!"
  FROM decisions.records r
 WHERE r.id IN (
       SELECT c.id
         FROM decisions.records c
        WHERE c.point = $1
          AND c.created_at >= $3
          AND c.mode = 'on'
          AND c.outcome = 'ok'
          AND c.model_requested NOT LIKE 'claude/%'
          AND c.question_refusals = 0
          AND c.answers IS NOT NULL
          AND c.id <> ALL ($5::bigint[])
          AND NOT sessions.a_program_drives(c.session_id)
          AND c.text_withdrawn_at IS NULL
          AND NOT eval.is_excluded(c.session_id, c.operator_turn_id)
          AND NOT EXISTS (SELECT 1 FROM decisions.outcomes o
                           WHERE o.record_id = c.id AND o.label_source = $2)
        ORDER BY random()
        LIMIT $4)
 ORDER BY random()
