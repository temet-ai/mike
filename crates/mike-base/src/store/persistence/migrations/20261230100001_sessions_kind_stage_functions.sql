-- #604: stage_cwd ranks with ask_kit_cwd (the two folders never overlap), and a stage session reads
-- as the old 'operator' class, as it did while it was held interactive. Mirrored in Rust by
-- session_state::kind::KindRule::rank and SessionKind::class_code, each with a parity test.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE FUNCTION sessions.kind_rule_rank(p_rule text)
RETURNS integer
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
SELECT CASE p_rule
    WHEN 'launch_seat'    THEN 13
    WHEN 'wright'         THEN 12
    WHEN 'codex'          THEN 11
    WHEN 'ask_kit_cwd'    THEN 10
    WHEN 'stage_cwd'      THEN 10
    WHEN 'entrypoint_sdk' THEN 9
    WHEN 'path'           THEN 8
    WHEN 'probe'          THEN 7
    WHEN 'jev_probe'      THEN 7
    WHEN 'probe_rejected' THEN 7
    WHEN 'lane'           THEN 6
    WHEN 'legacy_class'   THEN 5
    WHEN 'launch_plain'   THEN 4
    WHEN 'entrypoint_cli' THEN 3
    WHEN 'flow'           THEN 2
    WHEN 'none'           THEN 1
END
$$;

CREATE OR REPLACE FUNCTION sessions.session_class_of(p_kind text)
RETURNS text
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
SELECT CASE
    WHEN p_kind IN ('interactive', 'stage', 'unknown') THEN 'operator'
    WHEN p_kind IN ('print', 'ask_kit', 'wright_engineer', 'codex', 'agy') THEN 'synthetic'
    WHEN p_kind IN ('fleet_seat', 'template', 'workflow', 'subagent') THEN p_kind
END
$$;
