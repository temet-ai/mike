INSERT INTO memory.reply_links
       (message_id, session_id, later_turn_id, earlier_turn_id, read_as, is_quoted, open_because,
        seconds_after, read_at, changed_at)
SELECT x.message_id, x.session_id, x.later_turn_id, x.earlier_turn_id, x.read_as, x.is_quoted,
       x.open_because, x.seconds_after, $2::timestamptz,
       CASE WHEN x.read_as IS DISTINCT FROM 'the_later_exchange' THEN $2::timestamptz END
  FROM jsonb_to_recordset($1::jsonb) AS x(
           message_id bigint, session_id bigint, later_turn_id bigint, earlier_turn_id bigint,
           read_as text, is_quoted boolean, open_because text, seconds_after real)
ON CONFLICT (message_id) DO NOTHING
