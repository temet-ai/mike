-- #1126, #718: a project review reads only what the sessions' own tool calls settled. No model's
-- verdict counts, whichever model it was, nor a check by hand, whose writer is not proven.
-- Receipts are rare: 311 of the 14,089 lessons given from 20 November to 26 December 2026 have one. No
-- project gets the 20 a review waits for within a day, so one without a review now starts 90 days back.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE VIEW state.project_verdicts_waiting AS
SELECT s.project_id, v.supplied_item_id, v.available_at AS judged_at, i.lesson_id, i.session_id,
       v.verdict,
       CASE WHEN g.verdict = 'used' AND g.evidence ? 'action'
            THEN format('After it got this, the session ran %s.', g.evidence ->> 'action')
            WHEN g.verdict = 'ignored' AND g.evidence ? 'action'
            THEN format('The lesson forbids %s, and the session ran it after that.', g.evidence ->> 'action')
            WHEN g.evidence ? 'moment'
            THEN format('The %s this is about never came up before the next message.', g.evidence ->> 'moment')
            ELSE 'The session''s own tool calls settle this.' END AS rationale
  FROM decisions.independent_supply_verdicts v
  JOIN decisions.lesson_receipts g ON g.supplied_item_id = v.supplied_item_id
  JOIN memory.supplied_items i ON i.id = v.supplied_item_id AND i.lesson_id IS NOT NULL
  JOIN sessions.sessions s ON s.id = i.session_id
  JOIN projects.projects p ON p.id = s.project_id AND p.merged_into_id IS NULL
                          AND p.id IS DISTINCT FROM projects.sentinel_id()
  LEFT JOIN state.project_work w ON w.project_id = s.project_id AND w.purpose = 'memory_review'
  LEFT JOIN state.project_review_exceptions e
         ON e.project_work_id = w.id AND e.supplied_item_id = v.supplied_item_id
        AND e.judged_at = v.available_at
 WHERE v.available_at < now() - interval '5 minutes'
   AND coalesce(e.unread,
                (v.available_at, v.supplied_item_id)
                > (coalesce(w.read_judged_at, now() - interval '90 days'), coalesce(w.read_item_id, 0)));

COMMENT ON VIEW state.project_verdicts_waiting IS
    'mike#800, mike#1126, mike#718: each verdict of decisions.independent_supply_verdicts on a lesson given to a session of the project that the project''s review has not read. judged_at is when the receipt became available. No model''s verdict and no check by hand is in it.';
