-- What a request really carried: the words of the lesson as they stand in it, and the revision they belong
-- to. decision_known: one decision is known to have sent exactly this, for this place (a prompt or a tool
-- step). Where a decision did send it but it cannot be told which, the chance is not known either.
WITH session AS (
    SELECT s.id, sent.operator_turn_id,
           coalesce(sent_in.began_at, '-infinity'::timestamptz) AS context_began_at
      FROM sessions.sessions s
      LEFT JOIN requests.requests sent ON sent.id = $1
      LEFT JOIN LATERAL (
           SELECT c.began_at
             FROM state.session_contexts c
            WHERE c.session_id = s.id
              AND c.began_at <= sent.created_at
            ORDER BY c.began_at DESC, c.id DESC
            LIMIT 1) sent_in ON true
     WHERE s.session_uuid = $5
),
given AS (
    SELECT u.*, l.text AS now_says,
           coalesce(said.revision,
                    CASE WHEN regexp_replace(btrim(said.text), '\s+', ' ', 'g')
                              = regexp_replace(btrim(l.text), '\s+', ' ', 'g') THEN l.revision END)
               AS revision,
           said.text AS said, said.chosen_revision,
           CASE WHEN said.at_step THEN 'step' WHEN NOT said.at_step THEN 'prompt' END AS given_at,
           u.attempt IS NOT NULL AND said.chosen_for_it AS chosen_for_it
      FROM UNNEST($2::bigint[], $3::text[], $4::float8[], $7::text[], $8::float8[],
                  $9::float8[], $10::integer[], $11::bigint[], $12::boolean[], $13::integer[],
                  $14::uuid[], $15::float8[])
           WITH ORDINALITY
           AS u(lesson_id, route, score, chosen_by, situation_score, use_probability, fan,
                calibration_id, matched_by_words, supplies, attempt, chance, place)
     CROSS JOIN LATERAL jsonb_to_record($16::jsonb -> (u.place - 1)::integer) AS said(
           text text, revision integer, chosen_revision integer, at_step boolean, chosen_for_it boolean)
      JOIN memory.lessons l ON l.id = u.lesson_id
),
sent_as AS (
    SELECT g.*, g.chosen_for_it AND g.revision IS NOT NULL
                AND coalesce(g.chosen_revision, g.revision) = g.revision AS decision_known
      FROM given g
)
INSERT INTO memory.supplied_items
       (session_id, request_id, item_kind, lesson_id, route, score, chance, item_text,
        chosen_by, situation_score, use_probability, fan, calibration_id,
        matched_by_words, decision_attempt, lesson_revision, given_at, decision_known)
SELECT s.id, $1, 'lesson', u.lesson_id, u.route, u.score,
       CASE WHEN u.attempt IS NULL OR u.decision_known THEN u.chance END,
       coalesce(u.said, u.now_says), u.chosen_by, u.situation_score,
       u.use_probability, u.fan, u.calibration_id, u.matched_by_words, u.attempt, u.revision, u.given_at,
       u.decision_known
  FROM sent_as u
 CROSS JOIN session s
 CROSS JOIN LATERAL (
       SELECT count(*) FILTER (WHERE seen.request_id = $1) AS on_this_request,
              count(*) FILTER (WHERE carrier.operator_turn_id = s.operator_turn_id) AS in_turn,
              count(*) FILTER (WHERE seen.supplied_at >= s.context_began_at) AS in_context
         FROM memory.supplied_items seen
         JOIN requests.requests carrier ON carrier.id = seen.request_id
        WHERE seen.session_id = s.id
          AND seen.lesson_id = u.lesson_id
          AND seen.route = u.route) seen
 WHERE seen.on_this_request = 0
   AND (u.route = 'proxy'
        OR (seen.in_turn = 0
            AND ($6::bool OR seen.in_context < coalesce(u.supplies, 1))))
RETURNING route, octet_length(item_text)
