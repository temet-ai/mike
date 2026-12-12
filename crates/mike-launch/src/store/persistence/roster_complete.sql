INSERT INTO sessions.session_goals
    (session_id, goal, next_steps, set_by, display_name, goal_source, updated_at)
VALUES ($1, $2, $3, 'side-call', NULLIF($4, ''), 'side-call', now())
ON CONFLICT (session_id) DO UPDATE
   SET goal = CASE WHEN btrim(sessions.session_goals.goal) = ''
                        OR sessions.session_goals.goal_source = 'side-call'
                    THEN EXCLUDED.goal ELSE sessions.session_goals.goal END,
       goal_source = CASE WHEN btrim(sessions.session_goals.goal) = ''
                               OR sessions.session_goals.goal_source = 'side-call'
                           THEN 'side-call' ELSE sessions.session_goals.goal_source END,
       next_steps = EXCLUDED.next_steps,
       display_name = COALESCE(NULLIF(sessions.session_goals.display_name, ''), EXCLUDED.display_name),
       set_by = 'side-call', updated_at = now()
 WHERE sessions.session_goals.set_by = 'side-call' OR sessions.session_goals.updated_at < $5
