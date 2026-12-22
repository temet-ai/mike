-- mike#570: a lesson written after its session left '(no project)' kept that project, and a lesson there
-- is never promoted and reaches no session. Each one moves to the project its session is in now, with one
-- reattributed_project row in the consolidation audit. A lesson whose session still has no project stays.
-- Running it again moves only what has gone astray since, and records a run only when it moved something.
SET LOCAL lock_timeout = '10s';

INSERT INTO memory.consolidation_run_kinds (id, code) OVERRIDING SYSTEM VALUE
VALUES (5, 'project_repair') ON CONFLICT DO NOTHING;
SELECT setval('memory.consolidation_run_kinds_id_seq',
              (SELECT max(id) FROM memory.consolidation_run_kinds));

INSERT INTO memory.consolidation_action_kinds (id, code) OVERRIDING SYSTEM VALUE
VALUES (8, 'reattributed_project') ON CONFLICT DO NOTHING;
SELECT setval('memory.consolidation_action_kinds_id_seq',
              (SELECT max(id) FROM memory.consolidation_action_kinds));

WITH moved AS (
    UPDATE memory.lessons l
       SET project_id = s.project_id
      FROM sessions.sessions s
     WHERE s.id = l.session_id
       AND l.project_id = projects.sentinel_id()
       AND s.project_id <> projects.sentinel_id()
    RETURNING l.id, l.uuid, l.project_id, l.agent_id, l.session_id, s.session_uuid,
              l.source_turn_id, l.text, l.stage_id
),
run AS (
    INSERT INTO memory.consolidation_runs (run_kind_id, trigger_id, status_id, finished_at)
    SELECT k.id, t.id, st.id, now()
      FROM memory.consolidation_run_kinds k
      JOIN memory.consolidation_triggers t ON t.code = 'manual'
      JOIN memory.consolidation_run_statuses st ON st.code = 'completed'
     WHERE k.code = 'project_repair' AND EXISTS (SELECT 1 FROM moved)
    RETURNING id
),
given AS (
    SELECT i.lesson_id, count(*)::integer AS injections
      FROM memory.lesson_injections i JOIN moved m ON m.id = i.lesson_id
     GROUP BY i.lesson_id
)
INSERT INTO memory.consolidation_actions (
    run_id, lesson_id, lesson_uuid, project_id, agent_id, session_id, session_uuid,
    source_turn_id, files_touched, lesson_text, action_kind_id, outcome_id,
    before_stage_id, after_stage_id, injection_count
)
SELECT run.id, m.id, m.uuid, m.project_id, m.agent_id, m.session_id, m.session_uuid,
       m.source_turn_id, ot.files_touched, m.text, ak.id, oc.id,
       m.stage_id, m.stage_id, COALESCE(g.injections, 0)
  FROM moved m
  CROSS JOIN run
  JOIN memory.consolidation_action_kinds ak ON ak.code = 'reattributed_project'
  JOIN memory.consolidation_outcomes oc ON oc.code = 'applied'
  LEFT JOIN memory.operator_turns ot ON ot.id = m.source_turn_id
  LEFT JOIN given g ON g.lesson_id = m.id;
