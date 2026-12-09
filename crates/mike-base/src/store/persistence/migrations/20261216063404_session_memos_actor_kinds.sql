-- #634: two memo kinds. lesson_decided holds each lesson decided for a session context
-- (subkey '<context_id>:<lesson_id>'), so a lesson is asked about once per context across a
-- restart. side_call_backoff holds when the roster side call may next try a session after a
-- failure (subkey 'roster').
SET LOCAL lock_timeout = '2s';

ALTER TABLE state.session_memos DROP CONSTRAINT IF EXISTS session_memos_kind_check;
ALTER TABLE state.session_memos ADD CONSTRAINT session_memos_kind_check CHECK (kind IN (
    'lesson_score', 'steer_debounce', 'verdict_deferred', 'roster_delivered', 'notices_seen',
    'agent_lessons_client', 'agent_lessons_proxy', 'wake', 'filter_replay', 'client_take',
    'lesson_decided', 'side_call_backoff'
));
