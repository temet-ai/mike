UPDATE workspace.change_events
   SET detail = (detail - 'naming')
                || CASE WHEN detail->>'author' = 'pending' THEN '{"author": "unknown"}'::jsonb ELSE '{}'::jsonb END
 WHERE checkout = $1
   AND (detail ? 'naming' OR detail->>'author' = 'pending')
   AND coalesce((detail->'naming'->>'machine')::uuid, $2) IS NOT DISTINCT FROM $2
