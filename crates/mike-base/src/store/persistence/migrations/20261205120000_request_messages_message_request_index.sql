-- no-transaction
-- The first request that referenced a message (the one that stored it) is one index entry
-- here, instead of every later request's bridge row fetched from the heap and sorted. It
-- replaces idx_request_messages_message_id, which it covers, so writes keep one index on
-- message_id.
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_request_messages_message_request ON requests.messages (message_id, request_id);
