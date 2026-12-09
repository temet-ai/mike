-- no-transaction
-- idx_request_messages_message_request leads with message_id and serves every lookup this one did.
DROP INDEX CONCURRENTLY IF EXISTS requests.idx_request_messages_message_id;
