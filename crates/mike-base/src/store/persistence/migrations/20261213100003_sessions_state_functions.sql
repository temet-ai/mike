-- #626 change A: the SQL rules of a session's state, mirrored in Rust by
-- session_state::kind::KindRule (rank, supersedes), the class mapping and
-- session_state::lifecycle::Lifecycle::of, each with a parity test.
SET LOCAL lock_timeout = '2s';

-- The rank of the evidence that decided a session's kind, highest first. The three probe rules
-- share one rank. An unknown rule has no rank.
CREATE OR REPLACE FUNCTION sessions.kind_rule_rank(p_rule text)
RETURNS integer
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
SELECT CASE p_rule
    WHEN 'launch_seat'    THEN 13
    WHEN 'wright'         THEN 12
    WHEN 'codex'          THEN 11
    WHEN 'ask_kit_cwd'    THEN 10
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

-- Whether a kind decided by p_new may replace one decided by p_old: always over no rule, over a
-- lower rank, and a rejected probe over the provisional probe at the same rank.
CREATE OR REPLACE FUNCTION sessions.kind_rule_supersedes(p_new text, p_old text)
RETURNS boolean
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
SELECT COALESCE(
    p_old IS NULL
    OR sessions.kind_rule_rank(p_new) > sessions.kind_rule_rank(p_old)
    OR (p_old = 'probe' AND p_new = 'probe_rejected'),
    false)
$$;

-- The memory.turn_facts.session_class code a kind maps to, for readers of the old class.
CREATE OR REPLACE FUNCTION sessions.session_class_of(p_kind text)
RETURNS text
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
SELECT CASE
    WHEN p_kind IN ('interactive', 'unknown') THEN 'operator'
    WHEN p_kind IN ('print', 'ask_kit', 'wright_engineer', 'codex', 'agy') THEN 'synthetic'
    WHEN p_kind IN ('fleet_seat', 'template', 'workflow', 'subagent') THEN p_kind
END
$$;

-- ended when the latest end is at or after the latest activity; active with a request in the
-- last 15 minutes; open with a heartbeat or lease renewal in the last 15 minutes; idle otherwise.
-- greatest() skips NULLs, so any activity after an end reopens the session with no write.
CREATE OR REPLACE FUNCTION sessions.lifecycle(
    p_last_seen timestamptz,
    p_last_heartbeat_at timestamptz,
    p_ended_at timestamptz,
    p_lease_renewed_at timestamptz,
    p_released_at timestamptz)
RETURNS text
LANGUAGE sql STABLE PARALLEL SAFE AS $$
SELECT CASE
    WHEN greatest(p_ended_at, p_released_at)
         >= greatest(p_last_seen, p_last_heartbeat_at, p_lease_renewed_at) THEN 'ended'
    WHEN greatest(p_ended_at, p_released_at) IS NOT NULL
         AND greatest(p_last_seen, p_last_heartbeat_at, p_lease_renewed_at) IS NULL THEN 'ended'
    WHEN p_last_seen > now() - interval '15 minutes' THEN 'active'
    WHEN greatest(p_last_heartbeat_at, p_lease_renewed_at) > now() - interval '15 minutes' THEN 'open'
    ELSE 'idle'
END
$$;

-- The end that holds: the latest end when the lifecycle is ended, else NULL.
CREATE OR REPLACE FUNCTION sessions.effective_end(
    p_last_seen timestamptz,
    p_last_heartbeat_at timestamptz,
    p_ended_at timestamptz,
    p_lease_renewed_at timestamptz,
    p_released_at timestamptz)
RETURNS timestamptz
LANGUAGE sql STABLE PARALLEL SAFE AS $$
SELECT CASE
    WHEN sessions.lifecycle(p_last_seen, p_last_heartbeat_at, p_ended_at,
                            p_lease_renewed_at, p_released_at) = 'ended'
    THEN greatest(p_ended_at, p_released_at)
END
$$;
