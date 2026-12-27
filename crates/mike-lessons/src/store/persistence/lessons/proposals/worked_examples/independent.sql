WITH RECURSIVE behind AS (
    SELECT t.session_id, e.worked_request_ids[cardinality(e.worked_request_ids)] AS proof
      FROM memory.lesson_proposal_evidence e
      JOIN memory.operator_turns t ON t.id = e.operator_turn_id
     WHERE e.lesson_id = $1::bigint
), participants AS (
    SELECT session_id, max(proof) AS proof FROM behind GROUP BY session_id
    UNION ALL SELECT $2::bigint, $3::bigint
), line AS (
    SELECT s.id AS member, s.id AS ancestor, s.parent_session_id AS parent, 0 AS depth,
           a.proof, s.parent_via, s.first_seen, 'infinity'::timestamptz AS before
      FROM participants a
      JOIN sessions.sessions s ON s.id = a.session_id
    UNION ALL
    SELECT line.member, p.id, p.parent_session_id, line.depth + 1,
           line.proof, p.parent_via, p.first_seen,
           CASE WHEN line.parent_via = 'clear' THEN '-infinity'::timestamptz
                ELSE least(line.before, line.first_seen) END
      FROM line
      JOIN sessions.sessions p ON p.id = line.parent
     WHERE line.depth < 50
), tie AS (
    SELECT DISTINCT line.member, shared.key
      FROM line
      JOIN sessions.sessions s ON s.id = line.ancestor
     CROSS JOIN LATERAL (VALUES
            ('session ' || s.session_uuid::text),
            ('session ' || (s.launched_for ->> 'asker')),
            ('run ' || (s.launched_for ->> 'run_id')),
            ('issue ' || (s.launched_for ->> 'issue'))) AS shared(key)
     WHERE shared.key IS NOT NULL
), calls AS MATERIALIZED (
    SELECT p.member AS session_id, u.tool_name, u.created_at, r.created_at AS finished,
           u.request_id <= p.proof AS by_proof, u.file_path,
           CASE WHEN u.tool_name = 'Bash' THEN u.input ->> 'command' END AS cmd
      FROM line p
      JOIN tools.uses u ON u.session_id = p.ancestor AND u.created_at < p.before
      JOIN tools.results r ON r.tool_use_id = u.id AND NOT r.is_error AND r.created_at < p.before
     WHERE (u.tool_name IN ('Read','Write','Edit','MultiEdit') AND u.file_path LIKE '%/.claude/projects/%/memory/%.md')
        OR (u.tool_name = 'Bash' AND u.input ->> 'command' LIKE '%/.claude/projects/%/memory/%.md%')
), notes AS MATERIALIZED (
    SELECT c.session_id, c.created_at, c.finished, path,
           c.by_proof AND (c.tool_name = 'Read' OR (c.tool_name = 'Bash' AND m[1] IS NULL)) AS read_it,
           c.tool_name IN ('Write','Edit','MultiEdit') OR
               split_part(split_part(c.cmd, path, 2), E'\n' || m[1] || '=', 1)
                  ~ ('\mopen\(' || m[1] || $re$,\s*['"]w['"]\)\.write\($re$) AS wrote_it
      FROM calls c
     CROSS JOIN LATERAL regexp_match(c.cmd,
          $re$(?:^|[;\n])\s*(?:cat\s+|([a-zA-Z_]\w*)=)['"]?(/[^'";\s]+/\.claude/projects/[^/'";\s]+/memory/[\w.-]+\.md)(?=['";\s]|$)$re$) m
     CROSS JOIN LATERAL (SELECT CASE WHEN c.tool_name = 'Bash' THEN m[2] ELSE c.file_path END AS path) file
     WHERE path ~ '^/[^[:space:]]+/\.claude/projects/[^/]+/memory/[\w.-]+\.md$'
       AND path !~* '/memory/memory\.md$'
)
SELECT NOT EXISTS (
           SELECT 1
             FROM tie mine
             JOIN tie theirs ON theirs.key = mine.key
            WHERE mine.member = $2::bigint AND theirs.member IN (SELECT session_id FROM behind))
   AND NOT EXISTS (
           SELECT 1 FROM memory.supplied_items i
            WHERE i.lesson_id = $1::bigint AND i.session_id = $2::bigint)
   AND NOT EXISTS (
           SELECT 1
             FROM notes writer
             JOIN notes reader ON reader.path = writer.path AND reader.session_id <> writer.session_id
            WHERE writer.wrote_it AND reader.read_it AND writer.finished < reader.created_at
              AND $2::bigint IN (writer.session_id, reader.session_id))
   AND NOT EXISTS (
           SELECT 1
             FROM memory.lessons l
             JOIN tools.results r ON r.session_id = $2::bigint
            WHERE l.id = $1::bigint AND position(l.topic IN r.content::text) > 0)
