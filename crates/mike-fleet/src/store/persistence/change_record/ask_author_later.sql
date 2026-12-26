UPDATE workspace.change_author_questions q
   SET tries = q.tries + CASE WHEN $2 THEN 1 ELSE 0 END,
       ask_after = $3::timestamptz
                   + CASE WHEN $2
                          THEN least(interval '1 minute' * power(2, least(q.tries, 9)), interval '6 hours')
                          ELSE interval '5 minutes' END
 WHERE q.change_event_id = ANY($1::bigint[])
   AND q.settled_at IS NULL
