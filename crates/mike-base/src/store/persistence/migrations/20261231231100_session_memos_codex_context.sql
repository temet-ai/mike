-- #1066: one memo kind. codex_context holds what mike gave a Codex session with one prompt, keyed by
-- the id of the prompt's item, so the proxy puts the same text at the same place in every request.
SET LOCAL lock_timeout = '2s';

ALTER TABLE state.session_memos DROP CONSTRAINT IF EXISTS session_memos_kind_check;
ALTER TABLE state.session_memos ADD CONSTRAINT session_memos_kind_check CHECK (kind IN (
    'lesson_score', 'lesson_choice', 'steer_debounce', 'verdict_deferred', 'roster_delivered',
    'notices_seen', 'agent_lessons_client', 'agent_lessons_proxy', 'wake', 'filter_replay',
    'client_take', 'lesson_decided', 'side_call_backoff', 'supply_hold', 'codex_context'
));
