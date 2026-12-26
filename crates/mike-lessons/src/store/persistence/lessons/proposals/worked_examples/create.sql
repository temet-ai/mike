INSERT INTO memory.lessons
       (project_id, kind_id, text, text_sha256, stage_id, source_id, source_turn_id, session_id, request_id,
        embedding, embedding_model, embedded_at, placement_id, placement_reason, placed_at, audience, topic)
SELECT $1::bigint, k.id, $2::text, $3::bytea, st.id, so.id, $4::bigint, $5::bigint,
       (SELECT r.id FROM requests.requests r WHERE r.id = $6::bigint),
       $7::text::vector, $8::text, now(), pl.id, 'a worked example, found by a search', now(), 'any',
       CASE WHEN EXISTS (SELECT 1 FROM memory.lessons other
                          WHERE other.project_id = $1::bigint AND other.topic = $9::text)
            THEN $9::text || '-' || $4::bigint ELSE $9::text END
  FROM memory.lesson_kinds k
 CROSS JOIN memory.lesson_stages st
 CROSS JOIN memory.lesson_sources so
 CROSS JOIN memory.lesson_placements pl
 WHERE k.code = 'convention' AND st.code = 'raw' AND so.code = 'worked_example' AND pl.code = 'memory'
RETURNING id
