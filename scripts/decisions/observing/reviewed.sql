-- Every decision a standing note names, also where the reviewer could not tell or mike did not accept it.
SELECT jsonb_build_object('item_id', said.item_id,
                          'targets', coalesce(jsonb_agg(DISTINCT said.target) FILTER (WHERE said.target IS NOT NULL), '[]'))
  FROM (SELECT (e.one ->> 'item_id')::numeric AS item_id, e.one ->> 'target' AS target
          FROM workspace.session_notes n
         CROSS JOIN LATERAL jsonb_array_elements(CASE WHEN jsonb_typeof(n.data -> 'observations') = 'array'
                                                      THEN n.data -> 'observations' ELSE '[]' END) e (one)
         WHERE n.tags @> ARRAY['decision-evidence'] AND n.kind = 'decision_observations' AND n.status = 'done'
           AND jsonb_typeof(e.one -> 'item_id') = 'number') said
 GROUP BY said.item_id;
