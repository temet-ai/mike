, made_from AS MATERIALIZED (
    SELECT n.item_id,
           jsonb_agg(jsonb_build_object('kind', n.kind, 'id', n.id, 'digest', now.digest)
                     ORDER BY n.kind, n.number) AS origins
      FROM named n
      LEFT JOIN origins_now now ON now.kind = n.kind AND now.id = n.id
     WHERE n.kind <> 'turn_answer' OR now.digest IS NOT NULL
     GROUP BY n.item_id
), families AS MATERIALIZED (
    SELECT s.session_id, decisions.learning_group(s.session_id) AS family
      FROM (SELECT DISTINCT session_id FROM settled) s
)
SELECT s.item_id, s.session_id, own.family AS group_key, s.source_key,
       s.available_at, s.applied, s.moment_came, s.acted, s.followed, s.names,
       EXISTS (SELECT 1 FROM held_out h WHERE h.family = own.family) AS held_out, s.program, made_from.origins, one.decided_at, one.variant,
       one.state, one.numbers, one.answers, one.answered_variant
  FROM settled s
  JOIN told one ON one.item_id = s.item_id
  JOIN families own ON own.session_id IS NOT DISTINCT FROM s.session_id
  LEFT JOIN made_from ON made_from.item_id = s.item_id
 ORDER BY s.item_id
