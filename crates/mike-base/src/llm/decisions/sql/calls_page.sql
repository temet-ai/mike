SELECT jsonb_build_object(
           'id', r.id, 'asked_at', extract(epoch FROM r.created_at), 'point', r.point,
           'question_set', r.question_set, 'session_id', r.session_id, 'state', r.state,
           'questions', r.questions, 'answers', r.answers, 'served_model', r.served_model,
           'outcome', r.outcome)
  FROM decisions.replay_may_count_records($1) AS may (id)
  JOIN decisions.knows_whose_text($1) AS known (id) USING (id)
  JOIN decisions.records r USING (id)
 WHERE r.text_withdrawn_at IS NULL AND r.state <> '{}'
 ORDER BY r.id
