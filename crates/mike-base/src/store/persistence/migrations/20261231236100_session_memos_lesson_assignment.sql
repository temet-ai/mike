-- #718: one memo kind. lesson_assignment holds, for a lesson that a decision sends to a session, the
-- id of that decision's attempt and the chance it had, until the supply that carries it is recorded.
SET LOCAL lock_timeout = '2s';

ALTER TABLE state.session_memos DROP CONSTRAINT IF EXISTS session_memos_kind_check;
ALTER TABLE state.session_memos ADD CONSTRAINT session_memos_kind_check CHECK (kind IN (
    'lesson_score', 'lesson_choice', 'steer_debounce', 'verdict_deferred', 'roster_delivered',
    'notices_seen', 'agent_lessons_client', 'agent_lessons_proxy', 'wake', 'filter_replay',
    'client_take', 'lesson_decided', 'side_call_backoff', 'supply_hold', 'codex_context',
    'lesson_assignment'
));
