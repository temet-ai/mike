-- #626 change A: copy the Codex runtime ledger's facts onto the session rows it already holds,
-- the same copy observation_write::apply makes from now on. A NULL in the ledger never clears a
-- value the session row holds. A session with no kind becomes codex. A session whose ledger
-- lifecycle is terminal (ended or failed) and which the view does not already read as ended is
-- ended with runtime_ended, at or after its last activity so the view reads it as ended.
SET LOCAL lock_timeout = '2s';

UPDATE sessions.sessions s
   SET client         = coalesce(f.runtime, s.client),
       client_version = coalesce(f.source_version, s.client_version),
       model          = coalesce(f.observed_model, f.requested_model, s.model),
       context_window = coalesce(f.context_window::integer, s.context_window),
       kind           = coalesce(s.kind, 'codex'),
       kind_rule      = CASE WHEN s.kind IS NULL THEN 'codex' ELSE s.kind_rule END,
       ended_at       = CASE WHEN f.lifecycle IN ('ended', 'failed') AND l.ended_at IS NULL
                             THEN greatest(coalesce(f.lifecycle_at, f.observed_at), l.last_active_at)
                             ELSE s.ended_at END,
       ended_reason   = CASE WHEN f.lifecycle IN ('ended', 'failed') AND l.ended_at IS NULL
                             THEN 'runtime_ended'
                             ELSE s.ended_reason END
  FROM runtime.session_facts f
  JOIN sessions.session_lifecycle l ON l.session_id = f.session_id
 WHERE s.id = f.session_id
   AND (s.client, s.client_version, s.model, s.context_window, s.kind, s.ended_at)
       IS DISTINCT FROM (
           coalesce(f.runtime, s.client),
           coalesce(f.source_version, s.client_version),
           coalesce(f.observed_model, f.requested_model, s.model),
           coalesce(f.context_window::integer, s.context_window),
           coalesce(s.kind, 'codex'),
           CASE WHEN f.lifecycle IN ('ended', 'failed') AND l.ended_at IS NULL
                THEN greatest(coalesce(f.lifecycle_at, f.observed_at), l.last_active_at)
                ELSE s.ended_at END);
