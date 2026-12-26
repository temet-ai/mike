WITH RECURSIVE behind AS (
    SELECT t.session_id
      FROM memory.lesson_proposal_evidence e
      JOIN memory.operator_turns t ON t.id = e.operator_turn_id
     WHERE e.lesson_id = $1::bigint
), line AS (
    SELECT s.id AS member, s.id AS ancestor, s.parent_session_id AS parent, 0 AS depth
      FROM sessions.sessions s
     WHERE s.id = $2::bigint OR s.id IN (SELECT session_id FROM behind)
    UNION ALL
    SELECT line.member, p.id, p.parent_session_id, line.depth + 1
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
             FROM memory.lessons l
             JOIN tools.results r ON r.session_id = $2::bigint
            WHERE l.id = $1::bigint AND position(l.topic IN r.content::text) > 0)
