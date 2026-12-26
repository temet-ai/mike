-- A dropped finding was deleted from requests.diagnostics and its id, time and other_hits were lost. A replay
-- with another answer could even delete a finding that the stored decision keeps.
--
--   requests.diagnostic_withdrawals   every deleted finding as it was
--   requests.findings_decided         what is in force for each decided finding
--   requests.withdraw_findings()      deletes the dropped findings of a request, or of a time, and keeps them here
--   requests.restore_findings()       puts them back as they were
SET LOCAL lock_timeout = '2s';

ALTER TABLE requests.diagnostic_decisions
    ADD COLUMN other_hits jsonb,
    ADD COLUMN found_at   timestamptz;

COMMENT ON COLUMN requests.diagnostic_decisions.other_hits IS
    'As detected. A finding dropped before it was stored has no row in requests.diagnostics or diagnostic_withdrawals; this and found_at complete it.';

CREATE TABLE requests.diagnostic_withdrawals (
    id            bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    diagnostic_id bigint      NOT NULL,
    request_id    bigint      NOT NULL REFERENCES requests.requests (id) ON DELETE CASCADE,
    category      text        NOT NULL,
    match_start   integer     NOT NULL,
    analyzer      text        NOT NULL,
    advice        text        NOT NULL,
    matched_text  text        NOT NULL,
    match_range   jsonb       NOT NULL,
    other_hits    jsonb       NOT NULL,
    created_at    timestamptz NOT NULL,
    withdrawn_at  timestamptz NOT NULL DEFAULT now(),
    restored_at   timestamptz
);

CREATE INDEX idx_diagnostic_withdrawals_place
    ON requests.diagnostic_withdrawals (request_id, category, match_start);
CREATE UNIQUE INDEX uq_diagnostic_withdrawals_open
    ON requests.diagnostic_withdrawals (diagnostic_id) WHERE restored_at IS NULL;

COMMENT ON TABLE requests.diagnostic_withdrawals IS
    'Findings that were deleted from requests.diagnostics because the stored decision drops them, each with every column it had. requests.restore_findings() puts them back.';

CREATE VIEW requests.findings_decided AS
SELECT d.request_id, d.category, d.match_start, d.decided_at,
       d.kept OR EXISTS (
           SELECT 1
             FROM requests.diagnostic_withdrawals w
            WHERE w.request_id = d.request_id AND w.category = d.category
              AND w.match_start = d.match_start AND w.restored_at IS NOT NULL) AS kept
  FROM requests.diagnostic_decisions d;

COMMENT ON VIEW requests.findings_decided IS
    'What is in force for each decided finding: the first decision that was stored, or kept once a withdrawal was undone.';

CREATE FUNCTION requests.withdraw_findings(ids bigint[])
RETURNS bigint LANGUAGE sql AS $$
    WITH gone AS (
        DELETE FROM requests.diagnostics WHERE id = ANY(ids) RETURNING *
    ), remembered AS (
        INSERT INTO requests.diagnostic_withdrawals
            (diagnostic_id, request_id, category, match_start, analyzer, advice, matched_text,
             match_range, other_hits, created_at)
        SELECT id, request_id, category, (match_range ->> 0)::integer, analyzer, advice, matched_text,
               match_range, other_hits, created_at
          FROM gone
        RETURNING 1
    )
    SELECT count(*) FROM remembered
$$;

COMMENT ON FUNCTION requests.withdraw_findings(bigint[]) IS
    'Deletes these findings and keeps each of them whole in requests.diagnostic_withdrawals, in one statement.';

CREATE FUNCTION requests.restore_findings(wanted bigint[] DEFAULT NULL)
RETURNS TABLE (withdrawal_id bigint, diagnostic_id bigint, request_id bigint, restored boolean)
LANGUAGE sql AS $$
    WITH open AS MATERIALIZED (
        SELECT w.*
          FROM requests.diagnostic_withdrawals w
         WHERE w.restored_at IS NULL
           AND (wanted IS NULL OR w.id = ANY(wanted))
         ORDER BY w.id
           FOR UPDATE
    ), free AS (
        SELECT o.*
          FROM open o
         WHERE NOT EXISTS (
                   SELECT 1
                     FROM requests.diagnostics g
                    WHERE g.id = o.diagnostic_id
                       OR (g.request_id = o.request_id AND g.category = o.category
                           AND (g.match_range ->> 0)::integer = o.match_start))
           AND NOT EXISTS (
                   SELECT 1
                     FROM requests.diagnostic_withdrawals n
                    WHERE n.request_id = o.request_id AND n.category = o.category
                      AND n.match_start = o.match_start AND n.withdrawn_at > o.withdrawn_at)
    ), put_back AS (
        INSERT INTO requests.diagnostics
            (id, request_id, category, analyzer, advice, matched_text, match_range, other_hits, created_at)
        OVERRIDING SYSTEM VALUE
        SELECT f.diagnostic_id, f.request_id, f.category, f.analyzer, f.advice, f.matched_text,
               f.match_range, f.other_hits, f.created_at
          FROM free f
        RETURNING id
    ), marked AS (
        UPDATE requests.diagnostic_withdrawals w
           SET restored_at = now()
          FROM free f
          JOIN put_back p ON p.id = f.diagnostic_id
         WHERE w.id = f.id
        RETURNING w.id
    )
    SELECT o.id, o.diagnostic_id, o.request_id, m.id IS NOT NULL
      FROM open o
      LEFT JOIN marked m ON m.id = o.id
     ORDER BY o.id
$$;

COMMENT ON FUNCTION requests.restore_findings(bigint[]) IS
    'Puts withdrawn findings back with the id, time and content they had: all, or those withdrawals. Where the finding was captured again since, or withdrawn again later, the newer one stands and restored is false. A restored finding is not withdrawn again.';
