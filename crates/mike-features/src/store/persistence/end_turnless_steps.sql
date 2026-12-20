WITH ended AS (
    UPDATE state.session_inputs i
       SET completed_at=clock_timestamp(),result='no_turn',answers=NULL
      FROM requests.requests r
     WHERE i.work_id=ANY($1) AND r.id=i.request_id
       AND i.turn_id IS NULL AND i.completed_at IS NULL AND i.event<>'quiescence'
       AND r.operator_turn_id IS NULL
       AND r.completed_at<=now()-make_interval(secs=>$2::int)
    RETURNING i.id,i.work_id
), remaining AS (
    SELECT e.work_id,min(i.due_at) AS due_at
      FROM (SELECT DISTINCT work_id FROM ended) e
      LEFT JOIN state.session_inputs i ON i.work_id=e.work_id AND i.completed_at IS NULL
            AND i.id NOT IN (SELECT id FROM ended)
     GROUP BY e.work_id
), moved AS (
    UPDATE state.session_work w
       SET status=CASE WHEN r.due_at IS NULL THEN 'waiting' ELSE w.status END,
           due_at=coalesce(r.due_at,w.due_at),
           processed_generation=CASE WHEN r.due_at IS NULL THEN w.pending_generation
                                     ELSE w.processed_generation END,
           attempts=0,retry_reason='',last_result='no_turn',last_completed_at=now(),updated_at=now()
      FROM remaining r
     WHERE w.id=r.work_id AND w.status<>'running'
)
SELECT count(*) AS "ended!" FROM ended
