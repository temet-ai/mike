SELECT DISTINCT ON (least(d.source_project_id, d.target_project_id),
                    greatest(d.source_project_id, d.target_project_id))
       d.id,
       s.project_uuid AS source,
       t.project_uuid AS target,
       d.decision,
       d.mikes_answer,
       d.came_through,
       d.facts,
       d.decided_at
  FROM projects.pair_decisions d
  JOIN projects.projects s ON s.id = d.source_project_id
  JOIN projects.projects t ON t.id = d.target_project_id
 ORDER BY least(d.source_project_id, d.target_project_id),
          greatest(d.source_project_id, d.target_project_id),
          d.id DESC
