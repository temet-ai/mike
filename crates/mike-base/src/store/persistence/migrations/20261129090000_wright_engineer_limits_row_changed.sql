-- `proxy.row_changed` for wright.engineer_limits, so its readers keep the row
-- until the operator changes it instead of reading it on every worker tick.
--
-- The engineer worker's login check reads this one-row table every 60 s in
-- every serve process, before its lease check, about 120 reads an hour with no
-- writes. The row changes only through the operator's limits patch, so the
-- NOTIFY cost is negligible.

CREATE OR REPLACE FUNCTION mike.notify_row_changed_wright_engineer_limits()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('proxy.row_changed', json_build_object(
        'table',      'wright_engineer_limits',
        'id',         NEW.id::text,
        'session_id', NULL,
        'op',         TG_OP
    )::text);
    RETURN NULL;
END; $$;

CREATE OR REPLACE TRIGGER trg_wright_engineer_limits_row_changed
AFTER INSERT ON wright.engineer_limits
FOR EACH ROW EXECUTE FUNCTION mike.notify_row_changed_wright_engineer_limits();

CREATE OR REPLACE TRIGGER trg_wright_engineer_limits_row_changed_update
AFTER UPDATE ON wright.engineer_limits
FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*)
EXECUTE FUNCTION mike.notify_row_changed_wright_engineer_limits();
