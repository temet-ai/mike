-- no-transaction
-- 20261117100002 built idx_request_deltas_session_request with CREATE INDEX CONCURRENTLY IF NOT
-- EXISTS; where that build failed the index stayed invalid and reruns skipped it, and
-- 20261117100003 had already dropped the session_id index it replaced. Rebuilding makes it valid
-- wherever it is not.
REINDEX INDEX CONCURRENTLY requests.idx_request_deltas_session_request;
