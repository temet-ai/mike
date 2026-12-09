-- Rows written before temet-ai/mike#642 carry the proxy's process-local request counter in
-- request_id, root_request_id and repeat_of_request_id, not requests.requests ids: they don't join
-- to requests.requests, and the counter restarts at 1 on every boot and every machine. They can't
-- be mapped back. The held-blocks record rebuilds from live traffic, so they are deleted.

SET LOCAL lock_timeout = '5s';

DELETE FROM requests.injected_blocks;
