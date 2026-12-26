WITH authored AS (
        SELECT e.id, t.opened_by, f.prompt_kind,
               f.prompt_kind = 'genuine'
                   AND (t.opened_by = 'operator'
                        OR (t.opened_by IS NULL AND NOT sessions.a_program_drives(t.session_id)))
                   AS by_the_operator
          FROM memory.dossier_entries e
          JOIN memory.operator_turns t ON t.id = e.operator_turn_id
          JOIN memory.turn_facts f ON f.operator_turn_id = t.id
         WHERE e.kind = 'directive'
           AND e.source = 'capture'
           AND ($1::bigint[] IS NULL OR e.session_id = ANY($1))
    ), due AS MATERIALIZED (
        SELECT e.id, e.effective_at, e.source_ref, a.opened_by, a.prompt_kind,
               memory.directive_image(e.status, e.data, e.closed_at, e.close_recorded_at, e.closed_by) AS before
          FROM memory.dossier_entries e
          JOIN authored a ON a.id = e.id
         WHERE NOT a.by_the_operator
           AND e.status <> 'withdrawn'
           AND NOT EXISTS (SELECT 1 FROM memory.directive_withdrawals w
                            WHERE w.entry_id = e.id AND w.restored_because = 'by_hand')
         ORDER BY e.id
         LIMIT $2
           FOR UPDATE OF e SKIP LOCKED
    ), withdrawn AS (
        UPDATE memory.dossier_entries d
           SET data = (d.data - 'polarity')
                      || jsonb_build_object('read_as', d.data ->> 'polarity',
                                            'withheld', 'not_the_operators_prompt'),
               status = 'withdrawn',
               closed_at = u.effective_at,
               close_recorded_at = now(),
               closed_by = u.source_ref
          FROM due u
         WHERE d.id = u.id
        RETURNING d.id, d.session_id,
                  memory.directive_image(d.status, d.data, d.closed_at, d.close_recorded_at, d.closed_by) AS after
    ), remembered AS (
        INSERT INTO memory.directive_withdrawals (entry_id, reason, facts, before, after)
        SELECT u.id, 'not_the_operators_prompt',
               jsonb_build_object('opened_by', u.opened_by, 'prompt_kind', u.prompt_kind),
               u.before, w.after
          FROM due u
          JOIN withdrawn w ON w.id = u.id
    ), returned AS MATERIALIZED (
        SELECT r.session_id
          FROM memory.restore_directive_withdrawals(
                   ARRAY(SELECT w.id
                           FROM memory.directive_withdrawals w
                           JOIN authored a ON a.id = w.entry_id
                          WHERE w.restored_at IS NULL AND a.by_the_operator),
                   'the_operator_wrote_it') r
         WHERE r.restored
    )
SELECT session_id FROM withdrawn
UNION ALL
SELECT session_id FROM returned
