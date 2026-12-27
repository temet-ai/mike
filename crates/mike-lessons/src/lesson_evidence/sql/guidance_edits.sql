WITH edits AS MATERIALIZED (
    SELECT u.id, u.tool_name, u.file_path, u.created_at, r.session_id,
           coalesce(u.input ->> 'old_string', '') AS before,
           coalesce(u.input ->> 'new_string', u.input ->> 'content', '') AS after
      FROM tools.uses u
      JOIN tools.results done ON done.tool_use_id = u.id AND NOT done.is_error
      JOIN requests.requests r ON r.id = u.request_id
      JOIN sessions.sessions s ON s.id = r.session_id AND s.launcher IS DISTINCT FROM 'mike_job'
     WHERE u.operation = 'write' AND u.tool_name IN ('Edit', 'Write') AND u.created_at >= $1
       AND u.file_path LIKE ANY (ARRAY['%/SKILL.md', '%/agents/%.md', '%/memory/%.md',
                                       '%/CLAUDE.md', '%/AGENTS.md', '%/.claude/rules/%.md'])
),
proposed AS MATERIALIZED (
    SELECT left(btrim(l.text), 80) AS opening
      FROM memory.lesson_placement_reviews v
      JOIN memory.lessons l ON l.id = v.lesson_id
     WHERE v.decision = 'accepted'
),
groups AS (
    SELECT g.session_id, decisions.learning_group(g.session_id) AS group_key
      FROM (SELECT DISTINCT session_id FROM edits) g
)
SELECT e.id, e.tool_name AS tool, e.file_path AS path, e.session_id, g.group_key,
       e.created_at AS at, e.before, e.after,
       EXISTS (SELECT 1 FROM proposed p WHERE strpos(e.after, p.opening) > 0) AS proposed
  FROM edits e
  JOIN groups g ON g.session_id = e.session_id
 ORDER BY e.created_at, e.id
