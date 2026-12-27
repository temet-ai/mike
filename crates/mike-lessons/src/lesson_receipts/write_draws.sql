-- The same outcome again only moves checked_at. Another one is the next revision, available from now.
WITH given AS (
    SELECT * FROM jsonb_to_recordset($1::jsonb) AS g(
        draw_id bigint, censored text, orders boolean, bans boolean, names_moment boolean,
        request_id bigint, began_at timestamptz, closed_at timestamptz, did boolean, action_succeeded boolean, broke boolean,
        came_up boolean, did_before boolean, told boolean, delivered boolean, reached_otherwise boolean,
        reached_later boolean, later_requests integer, did_later boolean, broke_later boolean)
),
compared AS (
    SELECT g.*, coalesce(held.revision, 0) + 1 AS revision,
           held.draw_id IS NOT NULL
           AND (held.censored, held.orders, held.bans, held.names_moment, held.request_id, held.did, held.action_succeeded,
                held.broke, held.came_up, held.did_before, held.told, held.delivered,
                held.reached_otherwise, held.reached_later, held.later_requests, held.did_later,
                held.broke_later)
               IS NOT DISTINCT FROM
               (g.censored, g.orders, g.bans, g.names_moment, g.request_id, g.did, g.action_succeeded, g.broke, g.came_up,
                g.did_before, g.told, g.delivered, g.reached_otherwise, g.reached_later,
                g.later_requests, g.did_later, g.broke_later) AS same
      FROM given g
      LEFT JOIN decisions.lesson_draw_outcomes held ON held.draw_id = g.draw_id
),
checked AS (
    UPDATE decisions.lesson_draw_outcomes held SET checked_at = $2::timestamptz
      FROM compared c
     WHERE c.same AND held.draw_id = c.draw_id
)
INSERT INTO decisions.lesson_draw_outcomes
       (draw_id, revision, censored, orders, bans, names_moment, request_id, began_at, closed_at, did, action_succeeded,
        broke, came_up, did_before, told, delivered, reached_otherwise, reached_later, later_requests,
        did_later, broke_later, available_at, recorded_at, checked_at)
SELECT c.draw_id, c.revision, c.censored, c.orders, c.bans, c.names_moment, c.request_id, c.began_at,
       c.closed_at, c.did, c.action_succeeded, c.broke, c.came_up, c.did_before, c.told, c.delivered, c.reached_otherwise,
       c.reached_later, c.later_requests, c.did_later, c.broke_later, $2::timestamptz, $2::timestamptz,
       $2::timestamptz
  FROM compared c
 WHERE NOT c.same
    ON CONFLICT (draw_id) DO UPDATE
   SET revision = EXCLUDED.revision, censored = EXCLUDED.censored, orders = EXCLUDED.orders,
       bans = EXCLUDED.bans, names_moment = EXCLUDED.names_moment, request_id = EXCLUDED.request_id,
       began_at = EXCLUDED.began_at, closed_at = EXCLUDED.closed_at, did = EXCLUDED.did, action_succeeded = EXCLUDED.action_succeeded,
       broke = EXCLUDED.broke, came_up = EXCLUDED.came_up, did_before = EXCLUDED.did_before,
       told = EXCLUDED.told, delivered = EXCLUDED.delivered,
       reached_otherwise = EXCLUDED.reached_otherwise, reached_later = EXCLUDED.reached_later,
       later_requests = EXCLUDED.later_requests, did_later = EXCLUDED.did_later,
       broke_later = EXCLUDED.broke_later, available_at = EXCLUDED.available_at,
       recorded_at = EXCLUDED.recorded_at, checked_at = EXCLUDED.checked_at
