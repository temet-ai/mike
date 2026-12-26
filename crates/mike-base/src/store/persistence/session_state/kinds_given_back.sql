-- Files sessions as a person's again that were filed as a test and in which a person kept typing. The
-- question whether a session is a test is asked at its first short prompt, and a "continue" looks like
-- one. A session filed for its folder is given back when that folder is no temporary one any more.
WITH typed AS (
    SELECT t.session_id, count(*) AS prompts
      FROM memory.operator_turns t
      JOIN sessions.sessions p ON p.id = t.session_id
     WHERE p.kind = 'print' AND p.kind_rule IN ('probe', 'jev_probe', 'path')
       AND p.last_seen >= now() - interval '30 days'
       AND t.opened_by = 'operator'
     GROUP BY t.session_id
)
UPDATE sessions.sessions s
   SET kind = CASE WHEN s.client = 'codex' THEN 'codex' ELSE 'interactive' END,
       kind_rule = 'probe_rejected'
  FROM typed
 WHERE s.id = typed.session_id
   AND s.cwd IS NOT NULL
   AND s.cwd !~ '^(/private)?/tmp/|/scratchpad|/\.claude/\.cache/tmp/'
   AND NOT sessions.a_program_drives(s.id)
   AND (typed.prompts >= 3 OR s.kind_rule = 'path')
