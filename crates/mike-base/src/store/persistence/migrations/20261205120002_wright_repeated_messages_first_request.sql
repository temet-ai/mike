-- repeated_messages: find the request that stored each recent message by reading the first
-- (message_id, request_id) entry of idx_request_messages_message_request, instead of fetching
-- and sorting the bridge row of every later request that resent the message.
UPDATE wright.checks
   SET query = replace(query,
$old$first_use AS (
    SELECT DISTINCT ON (rm.message_id) rm.message_id, rm.request_id
      FROM requests.messages rm
      JOIN recent ON recent.id = rm.message_id
     ORDER BY rm.message_id, rm.request_id
),$old$,
$new$first_use AS (
    SELECT recent.id AS message_id, f.request_id
      FROM recent
      CROSS JOIN LATERAL (
          SELECT rm.request_id
            FROM requests.messages rm
           WHERE rm.message_id = recent.id
           ORDER BY rm.request_id
           LIMIT 1
      ) f
),$new$),
       updated_at = now()
 WHERE name = 'repeated_messages'
   AND query LIKE '%SELECT DISTINCT ON (rm.message_id) rm.message_id, rm.request_id%';
