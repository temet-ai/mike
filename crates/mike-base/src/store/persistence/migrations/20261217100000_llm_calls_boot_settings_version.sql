-- #633: every model call names the state it ran under, the boot of the process that made it
-- (state.boots.id) and the settings version in force. Catalogue columns, no FK and no index.
SET LOCAL lock_timeout = '2s';
ALTER TABLE llm.calls
    ADD COLUMN boot_id bigint,
    ADD COLUMN settings_version bigint;
