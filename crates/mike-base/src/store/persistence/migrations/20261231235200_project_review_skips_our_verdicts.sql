-- mike's own model judged almost no lesson as used, so a project review does not read its verdicts
-- (mike#1126). One that a person checked by hand is read.
CREATE OR REPLACE VIEW state.project_verdicts_waiting AS
SELECT s.project_id, v.supplied_item_id, v.judged_at, i.lesson_id, i.session_id,
       coalesce(v.hand_verdict, v.verdict) AS verdict, v.rationale
  FROM memory.supplied_item_verdicts v
  JOIN memory.supplied_items i ON i.id = v.supplied_item_id AND i.lesson_id IS NOT NULL
  JOIN sessions.sessions s ON s.id = i.session_id
  JOIN projects.projects p ON p.id = s.project_id AND p.merged_into_id IS NULL
                          AND p.id IS DISTINCT FROM projects.sentinel_id()
  LEFT JOIN state.project_work w ON w.project_id = s.project_id AND w.purpose = 'memory_review'
  LEFT JOIN state.project_review_exceptions e
         ON e.project_work_id = w.id AND e.supplied_item_id = v.supplied_item_id
        AND e.judged_at = v.judged_at
 WHERE v.judged_at < now() - interval '5 minutes'
   AND decisions.verdict_writer(v.model, v.hand_verdict IS NOT NULL) <> 'our_model'
   AND coalesce(e.unread,
                (v.judged_at, v.supplied_item_id)
                > (coalesce(w.read_judged_at, now() - interval '24 hours'), coalesce(w.read_item_id, 0)));
COMMENT ON VIEW state.project_verdicts_waiting IS
    'mike#800, mike#1126: each verdict on a lesson given to a session of the project that the project''s review has not read, without those by mike''s own model.';
