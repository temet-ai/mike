-- One statement that moves two counters locked their rows in the order its plan read them: by
-- name through the index, by place in the table otherwise. Two projects created at once could
-- take the two rows crosswise and one insert failed with "deadlock detected" (nightly run of
-- 24 December 2026). Both functions now lock the rows in name order before moving them.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE FUNCTION memory.bump_change_generation() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM 1 FROM memory.change_generations
      WHERE name = ANY (TG_ARGV) ORDER BY name FOR NO KEY UPDATE;
    UPDATE memory.change_generations
       SET generation = generation + 1, changed_at = now()
     WHERE name = ANY (TG_ARGV);
    RETURN NULL;
END;
$$;

CREATE OR REPLACE FUNCTION memory.bump_change_generation_if_rows() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM changed_rows) THEN
        PERFORM 1 FROM memory.change_generations
          WHERE name = ANY (TG_ARGV) ORDER BY name FOR NO KEY UPDATE;
        UPDATE memory.change_generations
           SET generation = generation + 1, changed_at = now()
         WHERE name = ANY (TG_ARGV);
    END IF;
    RETURN NULL;
END;
$$;
