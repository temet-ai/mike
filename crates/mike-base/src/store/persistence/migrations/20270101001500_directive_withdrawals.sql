SET LOCAL lock_timeout = '2s';

CREATE FUNCTION memory.directive_image(status text, data jsonb, closed_at timestamptz,
                                       close_recorded_at timestamptz, closed_by text)
RETURNS jsonb LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT jsonb_build_object('status', status, 'data', data,
                              'closed_at', closed_at AT TIME ZONE 'UTC',
                              'close_recorded_at', close_recorded_at AT TIME ZONE 'UTC',
                              'closed_by', closed_by)
$$;

COMMENT ON FUNCTION memory.directive_image(text, jsonb, timestamptz, timestamptz, text) IS
    'The columns of a directive that a withdrawal changes, written the same way in every time zone.';

CREATE TABLE memory.directive_withdrawals (
    id               bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    entry_id         bigint      REFERENCES memory.dossier_entries (id) ON DELETE CASCADE,
    proposal_id      bigint      REFERENCES memory.directive_proposals (id) ON DELETE CASCADE,
    reason           text        NOT NULL,
    facts            jsonb       NOT NULL,
    before           jsonb       NOT NULL,
    after            jsonb       NOT NULL,
    withdrawn_at     timestamptz NOT NULL DEFAULT now(),
    restored_at      timestamptz,
    restored_because text,
    CONSTRAINT directive_withdrawals_one_subject CHECK (num_nonnulls(entry_id, proposal_id) = 1),
    CONSTRAINT directive_withdrawals_reason_check CHECK (
        (entry_id IS NOT NULL AND reason = 'not_the_operators_prompt')
        OR (proposal_id IS NOT NULL AND reason = 'too_few_sessions_left')),
    CONSTRAINT directive_withdrawals_restored_whole CHECK (
        (restored_at IS NULL) = (restored_because IS NULL)),
    CONSTRAINT directive_withdrawals_restored_because_check CHECK (
        restored_because IN ('the_operator_wrote_it', 'by_hand'))
);

CREATE UNIQUE INDEX uq_directive_withdrawals_open_entry
    ON memory.directive_withdrawals (entry_id) WHERE restored_at IS NULL AND entry_id IS NOT NULL;
CREATE UNIQUE INDEX uq_directive_withdrawals_open_proposal
    ON memory.directive_withdrawals (proposal_id) WHERE restored_at IS NULL AND proposal_id IS NOT NULL;
CREATE INDEX idx_directive_withdrawals_entry ON memory.directive_withdrawals (entry_id);
CREATE INDEX idx_directive_withdrawals_proposal ON memory.directive_withdrawals (proposal_id);

COMMENT ON TABLE memory.directive_withdrawals IS
    'Directives that mike withdrew because the operator did not write the prompt, and standing-preference proposals that expired because of it: the row before and after, and the facts that led to it. memory.restore_directive_withdrawals() gives them back.';

CREATE FUNCTION memory.restore_directive_withdrawals(wanted bigint[] DEFAULT NULL,
                                                     because text DEFAULT 'by_hand')
RETURNS TABLE (withdrawal_id bigint, entry_id bigint, proposal_id bigint, session_id bigint, restored boolean)
LANGUAGE sql AS $$
    WITH open AS MATERIALIZED (
            SELECT w.*
              FROM memory.directive_withdrawals w
             WHERE w.restored_at IS NULL
               AND (wanted IS NULL OR w.id = ANY(wanted))
             ORDER BY w.id
               FOR UPDATE
        ), entries AS (
            UPDATE memory.dossier_entries d
               SET status = o.before ->> 'status',
                   data = o.before -> 'data',
                   closed_at = (o.before ->> 'closed_at')::timestamp AT TIME ZONE 'UTC',
                   close_recorded_at = (o.before ->> 'close_recorded_at')::timestamp AT TIME ZONE 'UTC',
                   closed_by = o.before ->> 'closed_by'
              FROM open o
             WHERE d.id = o.entry_id
               AND memory.directive_image(d.status, d.data, d.closed_at, d.close_recorded_at, d.closed_by)
                   = o.after
            RETURNING o.id, d.session_id
        ), proposals AS (
            UPDATE memory.directive_proposals p
               SET status = o.before ->> 'status', decision_note = o.before ->> 'decision_note'
              FROM open o
             WHERE p.id = o.proposal_id
               AND jsonb_build_object('status', p.status, 'decision_note', p.decision_note) = o.after
               AND NOT EXISTS (
                   SELECT 1 FROM memory.directive_proposals n
                    WHERE n.status = 'open' AND n.source = p.source AND n.scope = p.scope
                      AND n.project_id IS NOT DISTINCT FROM p.project_id
                      AND n.class = p.class AND n.polarity = p.polarity)
            RETURNING o.id
        ), given_back AS (
            SELECT id, session_id FROM entries
            UNION ALL
            SELECT id, NULL::bigint FROM proposals
        ), marked AS (
            UPDATE memory.directive_withdrawals w
               SET restored_at = now(), restored_because = because
              FROM given_back g
             WHERE w.id = g.id
            RETURNING w.id
        )
    SELECT o.id, o.entry_id, o.proposal_id, g.session_id, m.id IS NOT NULL
      FROM open o
      LEFT JOIN given_back g ON g.id = o.id
      LEFT JOIN marked m ON m.id = o.id
     ORDER BY o.id
$$;

COMMENT ON FUNCTION memory.restore_directive_withdrawals(bigint[], text) IS
    'Gives withdrawn directives and expired proposals back as they were: all, or the withdrawals with the given ids. A row that changed since is left as it is and comes back with restored = false. What is restored by hand is not withdrawn again.';
