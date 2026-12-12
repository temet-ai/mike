WITH eligible AS (
    SELECT w.id
      FROM state.session_work w
      JOIN sessions.sessions s ON s.id = w.session_id
      JOIN sessions.session_lifecycle lc ON lc.session_id = s.id
      LEFT JOIN sessions.session_goals sg ON sg.session_id = s.id
      LEFT JOIN LATERAL (
          SELECT count(*) AS calls FROM llm.call_attempts c
           WHERE c.session_id = s.id AND c.created_at > now() - interval '24 hours'
             AND (c.actor IS NULL OR c.actor <> ALL($9::text[]))
      ) usage ON true
     WHERE w.actor_kind = 'roster_side_call' AND w.actor_instance = 'default' AND w.purpose = 'identity'
       AND w.status = 'pending' AND w.pending_generation > w.processed_generation
       AND w.due_at <= now() AND w.attempts < 8
       AND w.input_closed_at > now() - make_interval(hours => $1::int)
       AND w.input_closed_at < now() - make_interval(secs => $2::int)
       AND COALESCE(s.kind, 'unknown') = ANY($5::text[])
       AND lc.lifecycle <> 'ended' AND lc.last_active_at > now() - interval '1 day'
       AND usage.calls < $8
       AND (sg.session_id IS NULL OR ((sg.set_by = 'side-call' OR sg.updated_at < w.input_changed_at)
            AND sg.updated_at < now() - make_interval(mins => $3::int)))
       AND EXISTS (SELECT 1 FROM state.boots b
                    WHERE b.id = $7 AND b.machine_uuid = $6 AND b.stopped_at IS NULL)
     ORDER BY w.due_at, w.id LIMIT $4
     FOR UPDATE OF w SKIP LOCKED
), claimed AS (
    UPDATE state.session_work w
       SET status = 'running', claim_machine_uuid = $6, claim_boot_id = $7,
           claim_expires_at = now() + interval '5 minutes', fence = w.fence + 1,
           claimed_generation = w.pending_generation, attempts = w.attempts + 1,
           updated_at = now()
      FROM eligible e WHERE w.id = e.id
    RETURNING w.id, w.session_id, w.claimed_generation, w.fence, w.claim_expires_at,
              w.input_turn_id, w.input_closed_at, w.input_changed_at
)
SELECT c.id AS "work_id!", c.claimed_generation AS "generation!", c.fence AS "fence!",
       c.claim_expires_at AS "expires_at!", c.input_turn_id AS "input_turn_id?",
       c.input_changed_at AS "input_changed_at!",
       s.id AS "session_id!", s.session_uuid AS "session_uuid!", s.title AS "title?",
       c.input_closed_at AS "last_closed_at!", sg.goal AS "goal?",
       sg.next_steps AS "next_steps?", sg.display_name AS "display_name?",
       sg.goal_source AS "goal_source?"
  FROM claimed c JOIN sessions.sessions s ON s.id = c.session_id
  LEFT JOIN sessions.session_goals sg ON sg.session_id = s.id
 ORDER BY c.id
