-- #719: a program that sends work back is not a person correcting it.
--
-- The ask ledger takes the kind of a message from the reaction it shows. It did so for the prompts of
-- programs as well, so a program's review findings and failed checks were stored as corrections.
-- ask_kinds.sql no longer does this. Here the entries it wrote go back to a clarification.
--
-- Only entries that the judge or the keywords set are changed. An entry the operator set stays, also one
-- set while this runs, because each row is locked before it is read. The old values of every changed row
-- are kept in memory.ask_kind_rewrites, and memory.restore_ask_kinds() gives them back to the rows nobody
-- has changed since.
SET LOCAL lock_timeout = '2s';

CREATE TABLE memory.ask_kind_rewrites (
    id                 bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    entry_id           bigint      NOT NULL REFERENCES memory.ask_ledger_entries (id) ON DELETE CASCADE,
    reason             text        NOT NULL,
    was_kind           text        NOT NULL,
    was_kind_source    text        NOT NULL,
    was_updated_at     timestamptz,
    became_kind        text        NOT NULL,
    became_kind_source text        NOT NULL,
    became_updated_at  timestamptz,
    restored_at        timestamptz,
    CONSTRAINT ask_kind_rewrites_reason_check CHECK (reason IN ('sent_by_a_program'))
);

CREATE INDEX idx_ask_kind_rewrites_entry ON memory.ask_kind_rewrites (entry_id);
CREATE UNIQUE INDEX uq_ask_kind_rewrites_open ON memory.ask_kind_rewrites (entry_id) WHERE restored_at IS NULL;

COMMENT ON TABLE memory.ask_kind_rewrites IS
'The kind of each ask ledger entry that a migration changed, as it was and as it was left. The words of the entry are not copied. memory.restore_ask_kinds() gives the old kind back.';

WITH due AS MATERIALIZED (
    SELECT a.id, a.kind, a.kind_source, a.kind_updated_at
      FROM memory.ask_ledger_entries a
     WHERE a.kind IN ('correction', 'redirect')
       AND a.kind_source IN ('judge', 'keyword')
       AND EXISTS (SELECT 1 FROM memory.operator_turns t
                    WHERE t.start_request_id = a.request_id AND t.opened_by = 'launcher')
       FOR UPDATE OF a
), kept AS (
    INSERT INTO memory.ask_kind_rewrites
           (entry_id, reason, was_kind, was_kind_source, was_updated_at,
            became_kind, became_kind_source, became_updated_at)
    SELECT d.id, 'sent_by_a_program', d.kind, d.kind_source, d.kind_updated_at,
           'clarification', 'keyword', now()
      FROM due d
    RETURNING entry_id, became_kind, became_kind_source, became_updated_at
)
UPDATE memory.ask_ledger_entries a
   SET kind = k.became_kind, kind_source = k.became_kind_source, kind_updated_at = k.became_updated_at
  FROM kept k
 WHERE a.id = k.entry_id;

CREATE FUNCTION memory.restore_ask_kinds(entries bigint[] DEFAULT NULL)
RETURNS TABLE (entry_id bigint, restored boolean)
LANGUAGE sql AS $$
    WITH open AS MATERIALIZED (
        SELECT w.*
          FROM memory.ask_kind_rewrites w
         WHERE w.restored_at IS NULL
           AND (entries IS NULL OR w.entry_id = ANY(entries))
         ORDER BY w.id
           FOR UPDATE
    ), given_back AS (
        UPDATE memory.ask_ledger_entries a
           SET kind = o.was_kind, kind_source = o.was_kind_source, kind_updated_at = o.was_updated_at
          FROM open o
         WHERE a.id = o.entry_id
           AND (a.kind, a.kind_source, a.kind_updated_at)
               IS NOT DISTINCT FROM (o.became_kind, o.became_kind_source, o.became_updated_at)
        RETURNING o.id
    ), marked AS (
        UPDATE memory.ask_kind_rewrites w
           SET restored_at = now()
          FROM given_back g
         WHERE w.id = g.id
        RETURNING w.id
    )
    SELECT o.entry_id, m.id IS NOT NULL
      FROM open o
      LEFT JOIN marked m ON m.id = o.id
     ORDER BY o.id
$$;

COMMENT ON FUNCTION memory.restore_ask_kinds(bigint[]) IS
'Gives ask ledger entries the kind back that a migration took from them: all, or those with the given ids. An entry that was changed since is left as it is and comes back with restored = false. The projection of a running mike sets the entry of a program''s prompt to a clarification again, so this is for going back to an older version.';
