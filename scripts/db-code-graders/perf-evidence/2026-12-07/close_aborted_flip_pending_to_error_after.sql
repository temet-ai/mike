WITH upd AS (
             UPDATE requests.requests r
                SET status_id = error_s.id,
                    completed_at = NOW()
               FROM requests.statuses error_s,
                    requests.statuses pending_s
              WHERE error_s.code = 'error'
                AND pending_s.code = 'pending'
                AND r.id = 1084209
                AND r.status_id = pending_s.id
              RETURNING r.id
         )
         INSERT INTO requests.errors (request_id, message)
         SELECT id, 'client cancelled'::text FROM upd
         RETURNING request_id;
