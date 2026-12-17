-- mike#779: what one actor has concluded about one session, one row per accepted version. The next
-- visit continues from the newest version. Rows are only added, so an earlier judgement can be rebuilt.
SET LOCAL lock_timeout = '2s';

CREATE TABLE state.actor_checkpoints (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    work_id bigint NOT NULL REFERENCES state.session_work(id) ON DELETE CASCADE,
    version integer NOT NULL CHECK (version > 0),
    input_id bigint REFERENCES state.session_inputs(id) ON DELETE SET NULL,
    input_done boolean NOT NULL,
    turn_id bigint REFERENCES memory.operator_turns(id) ON DELETE SET NULL,
    through_request_id bigint NOT NULL,
    through_ord integer NOT NULL,
    through_ask_id bigint,
    fence bigint NOT NULL,
    rubric text NOT NULL,
    model text NOT NULL,
    conversation jsonb,
    read_calls bigint[] NOT NULL DEFAULT '{}' CHECK (cardinality(read_calls) <= 500),
    body jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (work_id, version)
);
CREATE UNIQUE INDEX actor_checkpoints_final ON state.actor_checkpoints (input_id) WHERE input_done;
CREATE INDEX actor_checkpoints_input ON state.actor_checkpoints (input_id) WHERE input_id IS NOT NULL;
CREATE INDEX actor_checkpoints_turn ON state.actor_checkpoints (turn_id) WHERE turn_id IS NOT NULL;

COMMENT ON TABLE state.actor_checkpoints IS
    'mike#779: the accepted assessment of one actor about one session, by version.';
COMMENT ON COLUMN state.actor_checkpoints.input_done IS
    'True when this version was accepted with the result of its input. False for a portion read on the way.';
COMMENT ON COLUMN state.actor_checkpoints.through_request_id IS
    'With through_ord, the last tool call read. What was passed over is in body.later.';
COMMENT ON COLUMN state.actor_checkpoints.read_calls IS
    'tools.uses ids this version read. No id is in two versions of one work_id.';
COMMENT ON COLUMN state.actor_checkpoints.conversation IS
    'The provider conversation accepted with this version or carried on from an earlier one.';
