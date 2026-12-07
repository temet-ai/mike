-- #628: compressor_loop and wright_repair are no longer roles any build runs; their lease rows
-- (on deus and omit) only made the roles look held.
DELETE FROM llm.worker_leases WHERE role IN ('compressor_loop', 'wright_repair');
