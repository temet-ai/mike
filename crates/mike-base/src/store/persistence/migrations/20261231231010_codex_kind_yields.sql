-- #1066: that a session runs on Codex says nothing about who uses it, so the rule yields to every
-- rule that does: a launch, the folder, the entrypoint. Mirrored in Rust by
-- session_state::kind::KindRule::rank, with a parity test.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE FUNCTION sessions.kind_rule_rank(p_rule text)
RETURNS integer
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
SELECT CASE p_rule
    WHEN 'launch_seat'    THEN 13
    WHEN 'wright'         THEN 12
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
    WHEN 'codex'          THEN 2
    WHEN 'flow'           THEN 2
    WHEN 'none'           THEN 1
END
$$;
