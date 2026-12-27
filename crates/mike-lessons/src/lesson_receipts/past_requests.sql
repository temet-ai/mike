INSERT INTO decisions.past_lesson_requests (opportunity_id, request_id, checked_at)
SELECT found.opportunity_id, found.request_id, $3::timestamptz
  FROM unnest($1::uuid[], $2::bigint[]) AS found(opportunity_id, request_id)
ON CONFLICT (opportunity_id) DO NOTHING
