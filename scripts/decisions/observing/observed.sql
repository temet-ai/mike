SELECT to_regclass('decisions.session_observations') IS NOT NULL AS there \gset
\if :there
SELECT jsonb_build_object('item_id', v.item_id, 'targets', jsonb_agg(DISTINCT v.target))
  FROM decisions.session_observations v
 GROUP BY v.item_id;
\endif
