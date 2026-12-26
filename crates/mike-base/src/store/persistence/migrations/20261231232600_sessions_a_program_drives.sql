-- #1088: sessions in which every prompt is a program's: one of mike's jobs, an ask-kit question, a
-- script, or any session in a scratch folder that Claude Code makes for itself. The Rust rule is
-- session_state::origin::is_driven_by and session_state::kind::is_claude_scratch.
SET LOCAL lock_timeout = '5s';

CREATE OR REPLACE FUNCTION sessions.is_driven_by_a_program(launcher text, cwd text)
RETURNS boolean LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT coalesce(launcher IN ('mike_job', 'ask_kit', 'other_program'), false)
        OR coalesce(cwd ~ '^(/private)?/tmp/claude-[0-9]+/|/\.claude/\.cache/tmp/claude-[0-9]+/', false)
$$;

COMMENT ON FUNCTION sessions.is_driven_by_a_program(text, text) IS
    'Whether a program types every prompt of a session with this launcher and folder. Decisions of such a session are not scored and not drawn for a second answer.';
