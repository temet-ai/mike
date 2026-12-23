-- mike#831: a lookup carries the id its process started with (CLAUDE_CODE_SESSION_ID). A process that
-- resumes another session keeps that id, so it can name a session that did not ask. The event now keeps
-- the id the caller gave, apart from the session the lookup is attributed to.
--
-- A background task's output file lies in the folder of the id its process started with
-- (…/claude-<uid>/<project>/<id>/tasks/<task>.output), and agents.work_items has that path under the
-- session that was running. The index finds the sessions one process has run from its startup id.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.search_events ADD COLUMN caller_session_uuid uuid;

COMMENT ON COLUMN memory.search_events.caller_session_uuid IS
    'The session id the caller sent. session_id is the session that asked, NULL while none is known (mike#831).';

CREATE INDEX idx_search_events_caller ON memory.search_events (caller_session_uuid, created_at)
    WHERE caller_session_uuid IS NOT NULL;

CREATE FUNCTION agents.process_startup_session(output_path text) RETURNS uuid
LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE AS $$
    SELECT substring(output_path from
        '/claude-[0-9]+/[^/]+/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})/tasks/')::uuid
$$;

CREATE INDEX idx_work_items_process_startup_session
    ON agents.work_items (agents.process_startup_session(output_path))
    WHERE agents.process_startup_session(output_path) IS NOT NULL;

-- The pass that attributes lookups reads the last day's open ones every two minutes.
CREATE INDEX idx_search_events_unsettled ON memory.search_events (created_at)
    WHERE used_final_at IS NULL;

-- The default memory review brief now also counts the lookups whose session is not known. A stored
-- copy of the old default hides the new one; an edited brief is left alone.
DELETE FROM config.settings
 WHERE key = 'memory_review.brief'
   AND md5(value #>> '{}') = '376378e79a950d9ec6fccfcff716341d';
