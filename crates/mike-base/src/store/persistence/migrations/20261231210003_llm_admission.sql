SET LOCAL lock_timeout = '2s';

CREATE TABLE IF NOT EXISTS llm.call_admissions (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    attempt_uuid uuid NOT NULL UNIQUE,
    limiter_scope text NOT NULL CHECK (limiter_scope IN ('global', 'decisions', 'local')),
    role text NOT NULL CHECK (role IN ('steerer', 'session_judge', 'judge_worker',
        'lesson_relations', 'eval', 'lesson_proposer', 'unattributed', 'decision', 'side_call')),
    side_call_fallback boolean NOT NULL DEFAULT false,
    provider text NOT NULL CHECK (provider IN ('openrouter', 'claude', 'codex', 'agy', 'local')),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    session_id bigint REFERENCES sessions.sessions(id) ON DELETE SET NULL,
    actor text,
    machine_uuid uuid REFERENCES projects.machines(machine_uuid) ON DELETE SET NULL,
    boot_id bigint REFERENCES state.boots(id) ON DELETE SET NULL,
    call_id bigint UNIQUE REFERENCES llm.calls(id) ON DELETE SET NULL,
    completed_at timestamptz,
    outcome text NOT NULL DEFAULT 'uncertain' CHECK (outcome IN ('uncertain', 'ok',
        'http_error', 'timeout', 'truncated', 'transport_error', 'refused_ceiling',
        'refused_rate', 'refused_spend', 'schema_error', 'refused_session_cap'))
);

CREATE INDEX IF NOT EXISTS call_admissions_session_created
    ON llm.call_admissions(session_id, created_at);
CREATE INDEX IF NOT EXISTS call_admissions_scope_created
    ON llm.call_admissions(limiter_scope, created_at) INCLUDE (role);
CREATE INDEX IF NOT EXISTS call_admissions_machine
    ON llm.call_admissions(machine_uuid);
CREATE INDEX IF NOT EXISTS call_admissions_boot
    ON llm.call_admissions(boot_id);

COMMENT ON TABLE llm.call_admissions IS
    'Consumed call permits committed before dispatch. A missing receipt is an uncertain outcome, '
    'never a refundable lease. Global and decisions retain separate installation-wide limits; '
    'local calls only consume the session cap. Linked llm.calls rows are excluded from duplicate '
    'admission counts. Dollar spend remains measured from llm.calls.';

CREATE INDEX IF NOT EXISTS call_admissions_fallback_created
    ON llm.call_admissions(created_at) WHERE side_call_fallback;

CREATE OR REPLACE VIEW llm.call_attempts AS
SELECT a.id AS admission_id, a.call_id, a.created_at, a.limiter_scope,
       a.role, a.session_id, a.actor
  FROM llm.call_admissions a
UNION ALL
SELECT NULL::bigint AS admission_id, c.id AS call_id, c.created_at,
       CASE WHEN c.role = 'decision' THEN 'decisions' ELSE 'global' END AS limiter_scope,
       c.role, c.session_id, c.actor
  FROM llm.calls c
 WHERE c.outcome NOT LIKE 'refused%'
   AND NOT EXISTS (SELECT 1 FROM llm.call_admissions a WHERE a.call_id = c.id);
