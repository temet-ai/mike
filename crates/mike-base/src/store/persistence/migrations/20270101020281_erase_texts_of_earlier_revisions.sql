-- The erase after each write of examples compared every kept text with the newest revision of its
-- example, about 29,500 pages, and almost never found anything (#1183). A text now goes in the
-- statement that inserts the next revision, whichever writer or build inserts it. What is left for
-- the write itself is the expired texts, which an index finds.
--
-- The order matters, and all of it is one transaction. CREATE TRIGGER waits for every open write to
-- the table and holds new ones back until this commits. So the last statement sees every withdrawal
-- committed before the trigger, and the trigger sees every one after it, also from a machine that
-- still runs an older build. Writers insert examples before they touch texts, so none of them waits
-- for this migration while it waits for them.
SET LOCAL lock_timeout = '10s';

CREATE OR REPLACE FUNCTION decisions.erase_texts_of_earlier_revisions()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    -- ORDER BY with OFFSET 0 keeps Postgres on the unique index of the key.
    UPDATE decisions.learning_texts t
       SET ask = NULL, erased_at = now(), erased_why = gone.why
      FROM (SELECT DISTINCT ON (older.id) older.id,
                   CASE WHEN later.withdrawn THEN 'withdrawn' ELSE 'replaced' END AS why
              FROM added later
             CROSS JOIN LATERAL (
                   SELECT o.id
                     FROM decisions.learning_examples o
                    WHERE (o.point, o.variant, o.axis, o.item_key, o.source, o.source_version, o.source_key)
                        = (later.point, later.variant, later.axis, later.item_key, later.source,
                           later.source_version, later.source_key)
                      AND o.revision < later.revision
                    ORDER BY o.revision DESC
                   OFFSET 0) older
             WHERE later.revision > 1
             ORDER BY older.id, later.revision DESC) gone
     WHERE t.example_id = gone.id AND t.ask IS NOT NULL;
    RETURN NULL;
END $$;

COMMENT ON FUNCTION decisions.erase_texts_of_earlier_revisions() IS
    'Empties the texts of the revisions that the inserted ones replace or withdraw, in the same statement.';

CREATE OR REPLACE TRIGGER trg_learning_examples_erase_earlier_texts
AFTER INSERT ON decisions.learning_examples
REFERENCING NEW TABLE AS added
FOR EACH STATEMENT EXECUTE FUNCTION decisions.erase_texts_of_earlier_revisions();

UPDATE decisions.learning_texts t
   SET ask = NULL, erased_at = now(), erased_why = gone.why
  FROM (SELECT kept.example_id,
               CASE WHEN newest.withdrawn THEN 'withdrawn'
                    WHEN newest.id <> e.id THEN 'replaced'
                    WHEN kept.expires_at <= now() THEN 'expired' END AS why
          FROM decisions.learning_texts kept
          JOIN decisions.learning_examples e ON e.id = kept.example_id
         CROSS JOIN LATERAL (
               SELECT n.id, n.withdrawn
                 FROM decisions.learning_examples n
                WHERE (n.point, n.variant, n.axis, n.item_key, n.source, n.source_version, n.source_key)
                    = (e.point, e.variant, e.axis, e.item_key, e.source, e.source_version, e.source_key)
                ORDER BY n.revision DESC
                LIMIT 1) newest
         WHERE kept.ask IS NOT NULL) gone
 WHERE gone.example_id = t.example_id AND gone.why IS NOT NULL;
