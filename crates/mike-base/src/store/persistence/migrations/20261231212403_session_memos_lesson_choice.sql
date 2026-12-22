-- #705: one memo kind. lesson_choice holds which rule chose a lesson for the session and its
-- situation score (subkey the lesson id), beside lesson_score.
SET LOCAL lock_timeout = '2s';

ALTER TABLE state.session_memos DROP CONSTRAINT IF EXISTS session_memos_kind_check;
ALTER TABLE state.session_memos ADD CONSTRAINT session_memos_kind_check CHECK (kind IN (
    'lesson_score', 'lesson_choice', 'steer_debounce', 'verdict_deferred', 'roster_delivered',
    'notices_seen', 'agent_lessons_client', 'agent_lessons_proxy', 'wake', 'filter_replay',
    'client_take', 'lesson_decided', 'side_call_backoff'
));
