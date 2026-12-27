WITH replies AS MATERIALIZED (
        SELECT n.id AS reply_id, n.session_id, n.created_at AS decided_at, n.user_prompt AS next_prompt,
               p.id AS turn_id, coalesce(p.user_prompt, '') AS user_prompt
          FROM memory.operator_turns n
          JOIN memory.turn_facts f ON f.operator_turn_id = n.id
         CROSS JOIN LATERAL (
               SELECT t.id, t.user_prompt
                 FROM memory.turn_facts b
                 JOIN memory.operator_turns t ON t.id = b.operator_turn_id
                WHERE b.session_id = n.session_id
                  AND b.next_genuine_turn_id = n.id
                ORDER BY t.id DESC
                LIMIT 1) p
         WHERE n.created_at >= $1
           AND n.opened_by = 'operator'
           AND f.prompt_kind = 'genuine'
           AND char_length(n.user_prompt) <= 600
           AND n.user_prompt ~* '\m(merge|push|ship|land|deploy|release|commit|revert|undo|roll ?back|back|out|works?|working|broken|failing|wrong|changed|missed|forgot|skipped|finished?|complete|done)\M'
           AND NOT sessions.a_program_drives(n.session_id)
           AND NOT eval.is_excluded(n.session_id, n.id)
           AND NOT eval.is_excluded(n.session_id, p.id)
    ), calls AS MATERIALIZED (
        SELECT r.reply_id, q.operator_turn_id = r.reply_id AS is_after, u.id, u.created_at, u.tool_name,
               u.file_path, u.input ->> 'command' AS command,
               md5(u.input ->> 'old_string') AS was, md5(u.input ->> 'new_string') AS became
          FROM replies r
          JOIN requests.requests q ON q.operator_turn_id IN (r.reply_id, r.turn_id)
          JOIN tools.uses u ON u.request_id = q.id
           AND u.tool_name IN ('Bash', 'Edit', 'Write', 'MultiEdit', 'NotebookEdit')
          JOIN tools.results s ON s.tool_use_id = u.id AND NOT s.is_error
    ), landed AS (
        SELECT DISTINCT ON (c.reply_id) c.reply_id, c.id, c.created_at
          FROM calls c
         WHERE c.is_after
           AND c.command ~ '\m(gh pr merge|git (-C \S+ )?push)\M'
           AND EXISTS (SELECT 1 FROM calls b
                        WHERE b.reply_id = c.reply_id AND NOT b.is_after
                          AND (b.tool_name <> 'Bash'
                               OR b.command ~ '\m(gh pr create|git (-C \S+ )?commit)\M'))
           AND NOT EXISTS (SELECT 1 FROM calls e
                            WHERE e.reply_id = c.reply_id AND e.is_after AND e.id < c.id
                              AND e.tool_name <> 'Bash')
         ORDER BY c.reply_id, c.id
    ), undone AS (
        SELECT DISTINCT ON (c.reply_id) c.reply_id, c.id, c.created_at
          FROM calls c
          JOIN calls b ON b.reply_id = c.reply_id AND NOT b.is_after
         WHERE c.is_after
           AND ((c.tool_name = 'Edit' AND b.tool_name = 'Edit' AND c.file_path = b.file_path
                 AND c.was = b.became AND c.became = b.was)
                OR (c.command ~ '\mgit (-C \S+ )?(restore|checkout)\M' AND b.file_path IS NOT NULL
                    AND position(regexp_replace(b.file_path, '^.*/', '') IN c.command) > 0)
                OR (c.command ~ '\mgit (-C \S+ )?revert\M'
                    AND b.command ~ '\mgit (-C \S+ )?commit\M'))
         ORDER BY c.reply_id, c.id
    ), reworked AS (
        SELECT DISTINCT ON (c.reply_id) c.reply_id, c.id, c.created_at
          FROM calls c
          JOIN calls b ON b.reply_id = c.reply_id AND NOT b.is_after AND b.file_path = c.file_path
         WHERE c.is_after
           AND c.tool_name <> 'Bash'
           AND b.tool_name <> 'Bash'
         ORDER BY c.reply_id, c.id
    )
SELECT r.reply_id, r.session_id, r.decided_at, r.next_prompt, r.turn_id, r.user_prompt,
       said.answer AS closing_reply, l.id AS landed_by, l.created_at AS landed_at,
       u.id AS undone_by, u.created_at AS undone_at,
       w.id AS reworked_by, w.created_at AS reworked_at,
       decisions.learning_group(r.session_id) AS group_key
  FROM replies r
  LEFT JOIN landed l ON l.reply_id = r.reply_id
  LEFT JOIN undone u ON u.reply_id = r.reply_id
  LEFT JOIN reworked w ON w.reply_id = r.reply_id
  LEFT JOIN LATERAL memory.turn_answers(ARRAY[r.turn_id]) said ON true
 WHERE num_nonnulls(l.id, u.id, w.id) > 0
 ORDER BY r.reply_id
