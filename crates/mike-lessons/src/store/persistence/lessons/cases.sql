WITH holders AS (
    SELECT b.holder_id FROM memory.lesson_backers_v b WHERE b.lesson_id = $1
), evidence AS (
    SELECT e.id, e.operator_turn_id, e.finish_check_turn_id, e.verdict_id, e.interjection_id, e.created_at
      FROM memory.lesson_proposal_evidence e
      JOIN holders h ON h.holder_id = e.lesson_id
), stored AS (
    SELECT * FROM evidence
    UNION ALL
    SELECT 0, l.source_turn_id, NULL, NULL, NULL, l.created_at
      FROM memory.lessons l
     WHERE l.id = $1
       AND l.source_turn_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM evidence)
), behind AS (
    SELECT stored.*, count(*) OVER () AS stored_cases,
           count(finish_check_turn_id) OVER () AS stored_finds,
           count(COALESCE(verdict_id, interjection_id)) OVER () AS stored_corrections
      FROM stored
     ORDER BY created_at DESC, id DESC
     LIMIT $2
)
SELECT b.operator_turn_id AS "operator_turn_id!",
       b.finish_check_turn_id AS "check_turn_id?",
       (b.verdict_id IS NOT NULL OR b.interjection_id IS NOT NULL) AS "is_correction!",
       b.stored_cases AS "stored_cases!",
       b.stored_finds AS "stored_finds!",
       b.stored_corrections AS "stored_corrections!",
       s.session_uuid AS "session_id!",
       s.title AS "session_title?",
       p.project_path AS "project_path?",
       COALESCE(held.created_at, said.created_at, reply.created_at, turn.closed_at, b.created_at) AS "at!",
       turn.user_prompt AS "user_prompt?",
       opening.last_user_message AS "opening?",
       COALESCE(said.text, reply.human_prompt) AS "correction?",
       read.candidate ->> 'final_assistant_text' AS "answer_as_read?",
       read.candidate ->> 'correcting_message' AS "said_as_read?"
  FROM behind b
  JOIN memory.operator_turns turn ON turn.id = b.operator_turn_id
  JOIN sessions.sessions s ON s.id = turn.session_id
  LEFT JOIN projects.projects p ON p.id = s.project_id
  LEFT JOIN memory.operator_turns held ON held.id = b.finish_check_turn_id
  LEFT JOIN requests.requests opening ON opening.id = held.start_request_id
  LEFT JOIN memory.interjections said ON said.id = b.interjection_id
  LEFT JOIN memory.turn_facts facts ON facts.operator_turn_id = turn.id AND b.verdict_id IS NOT NULL
  LEFT JOIN requests.requests reply ON reply.id = facts.next_genuine_request_id
  LEFT JOIN memory.lesson_proposal_jobs read
         ON read.finish_check_turn_id = b.finish_check_turn_id
         OR read.verdict_id = b.verdict_id
         OR read.interjection_id = b.interjection_id
