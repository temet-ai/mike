-- #705: the lessons the situation rule cannot place, for the memory review.
CREATE VIEW state.lesson_situation_reach AS
WITH supplied AS (
    SELECT lesson_id, count(*) AS supplied
      FROM memory.supplied_items
     WHERE item_kind = 'lesson'
     GROUP BY lesson_id
),
situations AS (
    SELECT s.lesson_id, s.used_n, s.not_used_n,
           1 - (s.used_mean <=> s.not_used_mean) AS separation
      FROM memory.lesson_situations s
      JOIN memory.semantic_embedders e ON e.status = 'current' AND e.model = s.embedding_model
)
SELECT l.id AS lesson_id,
       coalesce(i.supplied, 0) AS supplied,
       coalesce(s.used_n, 0) AS used_n,
       coalesce(s.not_used_n, 0) AS not_used_n,
       s.separation,
       CASE WHEN i.supplied IS NULL THEN 'never_supplied'
            WHEN s.used_n = 0 AND s.not_used_n >= 20 THEN 'never_used'
            WHEN s.used_n + s.not_used_n >= 6 AND s.separation >= 0.99 THEN 'indistinct'
            ELSE 'placed'
       END AS reach
  FROM memory.lessons l
  JOIN memory.lesson_stages ls ON ls.id = l.stage_id
  JOIN memory.lesson_sources src ON src.id = l.source_id
  LEFT JOIN memory.lesson_routes r ON r.lesson_id = l.id
  LEFT JOIN supplied i ON i.lesson_id = l.id
  LEFT JOIN situations s ON s.lesson_id = l.id
 WHERE l.archived_at IS NULL
   AND l.retired_at IS NULL
   AND (l.expires_at IS NULL OR l.expires_at > now())
   AND (ls.code IN ('daily', 'long_term') OR (ls.code = 'raw' AND src.code = 'operator'))
   AND coalesce(r.route, 'injection') = 'injection';

COMMENT ON VIEW state.lesson_situation_reach IS
    'One row per active lesson delivered by injection: how often it was supplied, its used and not-used supplies on the embedding model of record, and reach. never_supplied: no supply yet. never_used: 20 or more judged supplies and none used, so the situation rule holds it back. indistinct: six or more, and its used and not-used means point the same way (separation, their cosine, at least 0.99), so the rule cannot tell them apart. placed: everything else, lessons with too little history to judge included. Read by the memory review brief.';
