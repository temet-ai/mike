-- Lessons that a client put into a prompt and that a captured request of the session really carried.
INSERT INTO memory.lesson_delivery_arms AS held
       (session_uuid, arm, last_delivery_at, deliveries, lessons_delivered, bytes_delivered)
VALUES ($1, 'mod', now(), 1, $2, $3)
    ON CONFLICT (session_uuid) DO UPDATE
   SET last_delivery_at = now(),
       deliveries = held.deliveries + 1,
       lessons_delivered = held.lessons_delivered + EXCLUDED.lessons_delivered,
       bytes_delivered = held.bytes_delivered + EXCLUDED.bytes_delivered
