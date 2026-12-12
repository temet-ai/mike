SET LOCAL lock_timeout = '2s';

CREATE TABLE IF NOT EXISTS state.session_work (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    session_id bigint NOT NULL REFERENCES sessions.sessions(id) ON DELETE CASCADE,
    actor_kind text NOT NULL,
    actor_instance text NOT NULL,
    purpose text NOT NULL,
    pending_generation bigint NOT NULL DEFAULT 1 CHECK (pending_generation > 0),
    processed_generation bigint NOT NULL DEFAULT 0 CHECK (processed_generation >= 0),
    due_at timestamptz NOT NULL,
    status text NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'running', 'waiting', 'failed')),
    retry_reason text NOT NULL DEFAULT '',
    attempts integer NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    claim_machine_uuid uuid REFERENCES projects.machines(machine_uuid) ON DELETE SET NULL,
    claim_boot_id bigint REFERENCES state.boots(id) ON DELETE SET NULL,
    fence bigint NOT NULL DEFAULT 0 CHECK (fence >= 0),
    claimed_generation bigint NOT NULL DEFAULT 0,
    claim_expires_at timestamptz,
    input_turn_id bigint REFERENCES memory.operator_turns(id) ON DELETE SET NULL,
    input_closed_at timestamptz NOT NULL,
    input_changed_at timestamptz NOT NULL DEFAULT now(),
    checkpoint_turn_id bigint REFERENCES memory.operator_turns(id) ON DELETE SET NULL,
    last_result text NOT NULL DEFAULT '',
    last_completed_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (session_id, actor_kind, actor_instance, purpose),
    CHECK (processed_generation <= pending_generation)
);

CREATE INDEX IF NOT EXISTS session_work_due
    ON state.session_work (actor_kind, actor_instance, purpose, due_at, id)
    WHERE status = 'pending';
CREATE INDEX IF NOT EXISTS session_work_expired
    ON state.session_work (actor_kind, claim_expires_at, id) WHERE status = 'running';
CREATE INDEX IF NOT EXISTS session_work_input_age
    ON state.session_work (actor_kind, input_closed_at) WHERE status = 'pending';
CREATE INDEX IF NOT EXISTS session_work_claim_machine
    ON state.session_work (claim_machine_uuid) WHERE claim_machine_uuid IS NOT NULL;
CREATE INDEX IF NOT EXISTS session_work_claim_boot
    ON state.session_work (claim_boot_id) WHERE claim_boot_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS session_work_input_turn
    ON state.session_work (input_turn_id) WHERE input_turn_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS session_work_checkpoint_turn
    ON state.session_work (checkpoint_turn_id) WHERE checkpoint_turn_id IS NOT NULL;

CREATE OR REPLACE FUNCTION state.enqueue_roster_work()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.closed_at IS NULL OR NEW.closed_at < now() - interval '6 hours' THEN
        RETURN NULL;
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM sessions.sessions s
        JOIN sessions.session_lifecycle lc ON lc.session_id = s.id
         WHERE s.id = NEW.session_id AND lc.lifecycle <> 'ended'
           AND COALESCE(s.kind, 'unknown') IN ('interactive', 'stage', 'unknown', 'fleet_seat', 'template', 'codex')
    ) THEN
        RETURN NULL;
    END IF;
    INSERT INTO state.session_work AS w
        (session_id, actor_kind, actor_instance, purpose, due_at, input_turn_id, input_closed_at)
    VALUES (NEW.session_id, 'roster_side_call', 'default', 'identity',
            now() + interval '2 minutes', NEW.id, NEW.closed_at)
    ON CONFLICT (session_id, actor_kind, actor_instance, purpose) DO UPDATE SET
        pending_generation = w.pending_generation + 1,
        due_at = now() + interval '2 minutes',
        status = CASE WHEN w.status = 'running' THEN 'running' ELSE 'pending' END,
        retry_reason = '',
        attempts = CASE WHEN w.status = 'running' THEN w.attempts ELSE 0 END,
        input_turn_id = CASE WHEN EXCLUDED.input_closed_at >= w.input_closed_at
                             THEN EXCLUDED.input_turn_id ELSE w.input_turn_id END,
        input_closed_at = GREATEST(w.input_closed_at, EXCLUDED.input_closed_at),
        input_changed_at = now(),
        updated_at = now();
    RETURN NULL;
END; $$;

CREATE OR REPLACE TRIGGER trg_roster_work_closed_insert
AFTER INSERT ON memory.operator_turns FOR EACH ROW
WHEN (NEW.closed_at IS NOT NULL)
EXECUTE FUNCTION state.enqueue_roster_work();

CREATE OR REPLACE TRIGGER trg_roster_work_closed_update
AFTER UPDATE OF closed_at, session_id, user_prompt, final_assistant_text, files_touched
ON memory.operator_turns FOR EACH ROW
WHEN (NEW.closed_at IS NOT NULL AND
    (OLD.closed_at, OLD.session_id, OLD.user_prompt, OLD.final_assistant_text, OLD.files_touched)
    IS DISTINCT FROM
    (NEW.closed_at, NEW.session_id, NEW.user_prompt, NEW.final_assistant_text, NEW.files_touched))
EXECUTE FUNCTION state.enqueue_roster_work();

CREATE OR REPLACE FUNCTION state.notify_session_work()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('proxy.row_changed', json_build_object(
        'table', 'session_work', 'id', 'state.session_work', 'session_id', NULL, 'op', TG_OP
    )::text);
    RETURN NULL;
END; $$;

CREATE OR REPLACE TRIGGER trg_session_work_inserted
AFTER INSERT ON state.session_work FOR EACH STATEMENT
EXECUTE FUNCTION state.notify_session_work();

CREATE OR REPLACE TRIGGER trg_session_work_pending
AFTER UPDATE OF pending_generation ON state.session_work FOR EACH ROW
WHEN (OLD.pending_generation IS DISTINCT FROM NEW.pending_generation)
EXECUTE FUNCTION state.notify_session_work();

INSERT INTO state.session_work
    (session_id, actor_kind, actor_instance, purpose, due_at, input_turn_id, input_closed_at, input_changed_at)
SELECT DISTINCT ON (ot.session_id) ot.session_id, 'roster_side_call', 'default', 'identity',
       GREATEST(ot.closed_at + interval '2 minutes',
                COALESCE(sg.updated_at + interval '15 minutes', ot.closed_at),
                COALESCE(m.expires_at, ot.closed_at)),
       ot.id, ot.closed_at, ot.closed_at
  FROM memory.operator_turns ot
  JOIN sessions.sessions s ON s.id = ot.session_id
  JOIN sessions.session_lifecycle lc ON lc.session_id = s.id
  LEFT JOIN sessions.session_goals sg ON sg.session_id = s.id
  LEFT JOIN state.session_memos m ON m.session_uuid = s.session_uuid
       AND m.kind = 'side_call_backoff' AND m.subkey = 'roster'
 WHERE ot.closed_at > now() - interval '6 hours'
   AND COALESCE(s.kind, 'unknown') IN ('interactive', 'stage', 'unknown', 'fleet_seat', 'template', 'codex')
   AND lc.lifecycle <> 'ended'
   AND (sg.session_id IS NULL OR sg.updated_at < ot.closed_at)
 ORDER BY ot.session_id, ot.closed_at DESC, ot.id DESC
ON CONFLICT (session_id, actor_kind, actor_instance, purpose) DO NOTHING;

CREATE OR REPLACE FUNCTION state.guard_roster_work_result()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.set_by IS DISTINCT FROM 'side-call' THEN
        RETURN NEW;
    END IF;
    PERFORM id FROM state.session_work
     WHERE id = NULLIF(current_setting('mike.roster_work_id', true), '')::bigint
       AND fence = NULLIF(current_setting('mike.roster_fence', true), '')::bigint
       AND session_id = NEW.session_id AND actor_kind = 'roster_side_call'
       AND actor_instance = 'default' AND purpose = 'identity'
       AND status = 'running' AND claim_expires_at > now()
     FOR UPDATE;
    IF NOT FOUND THEN
        RETURN NULL;
    END IF;
    RETURN NEW;
END; $$;

CREATE OR REPLACE TRIGGER trg_roster_work_result_guard
BEFORE INSERT OR UPDATE ON sessions.session_goals FOR EACH ROW
EXECUTE FUNCTION state.guard_roster_work_result();

DELETE FROM llm.worker_leases WHERE role = 'side_call_roster';
