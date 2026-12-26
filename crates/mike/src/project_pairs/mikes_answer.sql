SELECT CASE
           WHEN EXISTS (SELECT 1 FROM projects.pairs_shown p WHERE p.pair_key = $1 AND p.is_known)
             OR EXISTS (SELECT 1
                          FROM decisions.answers_shown a
                          JOIN decisions.items i ON i.id = a.item_id
                          JOIN decisions.opportunities o ON o.id = i.opportunity_id
                         WHERE o.point = 'project_merge' AND i.item_key = $1) THEN 'shown'
           WHEN EXISTS (SELECT 1 FROM projects.pairs_shown p WHERE p.pair_key = $1) THEN 'unknown'
           ELSE 'not_shown' END
