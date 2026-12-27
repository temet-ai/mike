-- Which of the events in events.sql count, and what each one showed.
authors AS MATERIALIZED (
    SELECT a.lesson_id
      FROM memory.lesson_authors(ARRAY(SELECT DISTINCT lesson_id FROM events)) a
     WHERE a.author = 'generated'
),
-- What a session had in front of it: its own words, and those of the sessions it went on from.
lines AS (
    SELECT session_id, session_id AS seen_id FROM events
    UNION
    SELECT n.session_id, s.parent_session_id
      FROM lines n
      JOIN sessions.sessions s ON s.id = n.seen_id
     WHERE s.parent_session_id IS NOT NULL AND s.parent_via IS DISTINCT FROM 'clear'
),
links AS MATERIALIZED (
    SELECT r.from_lesson_id AS one, r.to_lesson_id AS other
      FROM memory.lesson_relations r
      JOIN memory.lesson_relation_kinds k ON k.id = r.kind_id AND k.code <> 'contradicts'
      JOIN memory.lesson_relation_statuses s ON s.id = r.status_id AND s.code <> 'rejected'
    UNION ALL
    SELECT l.id, l.duplicate_of_id FROM memory.lessons l WHERE l.duplicate_of_id IS NOT NULL
),
-- Every other lesson that says the same: earlier wordings, copies and narrower ones.
kin AS (
    SELECT lesson_id, lesson_id AS says_it FROM events
    UNION
    SELECT kin.lesson_id, linked.other
      FROM kin
      JOIN (SELECT one, other FROM links UNION ALL SELECT other, one FROM links) linked
        ON linked.one = kin.says_it
),
families AS MATERIALIZED (
    SELECT * FROM decisions.lesson_task_families(ARRAY(SELECT DISTINCT session_id FROM events))
),
-- The work around the event: the turn of its request and the machine turns after it.
placed AS MATERIALIZED (
    SELECT ev.*, e.project_id, e.revision, e.text, e.kind, e.source, e.audience, e.audience_role, e.named_file, e.words,
           q.model, CASE WHEN ev.basis='checked' THEN ev.had_by ELSE q.created_at END AS began, q.claude_code_agent_id AS agent,
           array_append(f.reply_window_segment_ids, t.id) AS turns
      FROM events ev
      JOIN eligible e ON e.lesson_id = ev.lesson_id
      JOIN authors a ON a.lesson_id = ev.lesson_id
      JOIN requests.requests q ON q.id = ev.request_id AND q.session_id = ev.session_id AND q.model IS NOT NULL
      JOIN sessions.sessions s ON s.id = ev.session_id
       AND coalesce(s.kind, 'unknown') IN ('interactive', 'stage', 'unknown', 'codex', 'fleet_seat')
      JOIN projects.projects p ON p.id = s.project_id AND coalesce(p.merged_into_id, p.id) = e.project_id
      JOIN memory.operator_turns t ON t.id = q.operator_turn_id AND t.closed_at < $1::timestamptz
      JOIN memory.turn_facts f ON f.operator_turn_id = t.id AND f.built_at < $1::timestamptz
     WHERE NOT EXISTS (SELECT 1 FROM lines n
                        WHERE n.session_id = ev.session_id AND n.seen_id IN (e.written_in, e.learned_in))
),
judged AS MATERIALIZED (
    SELECT w.session_id, w.request_id, w.lesson_id, w.project_id, w.revision, w.text, w.kind, w.source,
           w.audience, w.audience_role, w.model,
           coalesce('issue:' || lower(assignment.issue), families.family) AS family,
           families.cohort || coalesce('/role/' || assignment.role, '') AS cohort, w.at,
           CASE WHEN w.basis <> 'said_again' THEN w.basis
                WHEN had.it THEN 'supplied' ELSE 'withheld' END AS basis,
           CASE WHEN stop.loss THEN 'missed' ELSE w.outcome END AS outcome
      FROM placed w
      JOIN families ON families.session_id = w.session_id
      LEFT JOIN jsonb_to_recordset($2::jsonb) assignment(lesson_id bigint,request_id bigint,issue text,role text,offered_at timestamptz)
             ON assignment.lesson_id=w.lesson_id AND assignment.request_id=w.request_id
            AND assignment.issue IS NOT NULL AND w.basis IN ('other_absent','other_given')
     CROSS JOIN LATERAL (
           SELECT EXISTS (
               SELECT 1
                 FROM lines n
                 JOIN memory.supplied_items i ON i.session_id = n.seen_id
                WHERE n.session_id = w.session_id AND i.supplied_at < w.had_by
                  AND (i.decision_attempt = w.attempt_id AND i.lesson_id = w.lesson_id) IS NOT TRUE
                  AND (strpos(lower(i.item_text), w.cue) > 0
                       OR strpos(lower(i.item_text), lower(w.text)) > 0
                       OR i.lesson_id IN (SELECT kin.says_it FROM kin WHERE kin.lesson_id = w.lesson_id)))
           ) had(it)
     -- A lesson that names mike's rules file may have been read there. Only a record of that file from before the
     -- work, with neither the lesson, a copy nor its words under another id, rules it out. This holds back a success
     -- and never a loss.
     CROSS JOIN LATERAL (
           SELECT w.named_file IS NOT NULL AND EXISTS (
               SELECT 1
                 FROM lines n
                 LEFT JOIN memory.standing_lessons_seen file ON file.session_id = n.seen_id
                  AND file.first_request_id <= w.request_id AND file.seen_at < w.had_by
                WHERE n.session_id = w.session_id
                  AND (file.session_id IS NULL OR EXISTS (
                      SELECT 1
                        FROM unnest(file.lesson_ids) carried(id)
                        LEFT JOIN memory.lessons l ON l.id = carried.id
                       WHERE l.id IS NULL
                          OR l.id IN (SELECT kin.says_it FROM kin WHERE kin.lesson_id = w.lesson_id)
                          OR strpos(lower(l.text), w.cue) > 0
                          OR strpos(lower(regexp_replace(btrim(l.text), '\s+', ' ', 'g')), lower(w.words)) > 0)))
           ) in_file(maybe)
     CROSS JOIN LATERAL (
           SELECT count(*) = cardinality(w.turns)
                  AND NOT bool_or(f.aborted OR f.interrupted OR f.next_state = 'pending'
                                  OR f.finish_check IS NOT DISTINCT FROM 'found') AS whole,
                  max(f.last_change_at) AS changed_at
             FROM memory.turn_facts f
            WHERE f.operator_turn_id = ANY (w.turns) AND f.built_at < $1::timestamptz) work
      LEFT JOIN LATERAL (
           SELECT ran.seen ->> 'exit_code' AS exit_code, (ran.seen ->> 'at')::timestamptz AS checked_at
             FROM memory.turn_facts f
            CROSS JOIN LATERAL jsonb_array_elements(f.checks_run) ran(seen)
            WHERE f.operator_turn_id = ANY (w.turns) AND f.built_at < $1::timestamptz
              AND (ran.seen ->> 'at')::timestamptz >= coalesce(work.changed_at, '-infinity')
            ORDER BY (ran.seen ->> 'at')::timestamptz DESC
            LIMIT 1) last_check ON true
     CROSS JOIN LATERAL (
        SELECT EXISTS (
           SELECT 1 FROM memory.operator_turns t WHERE t.id=ANY(w.turns)
              AND t.reaction IN ('corrected','redirected') AND t.outcome_projected_at < $1
        ) AS disputed,
        EXISTS (
           SELECT 1 FROM memory.operator_turns t WHERE t.id=ANY(w.turns)
              AND t.reaction='corrected' AND t.outcome_projected_at < $1
        ) AS corrected
     ) later
     CROSS JOIN LATERAL (
        SELECT w.basis IN ('checked_absent','checked_given','other_absent','other_given')
           AND (later.corrected OR (work.whole AND last_check.exit_code <> '0' AND last_check.checked_at >= greatest(w.began,assignment.offered_at)))
     ) stop(loss)
     WHERE (w.basis IN ('checked','supplied', 'said_again', 'other_given') OR NOT had.it)
       AND (w.basis <> 'earlier' OR NOT EXISTS (
           SELECT 1
             FROM lines n
             JOIN memory.operator_turns said ON said.session_id = n.seen_id
            WHERE n.session_id = w.session_id AND said.created_at < w.had_by
              AND strpos(lower(said.user_prompt), w.cue) > 0))
       AND NOT EXISTS (
           SELECT 1
             FROM requests.requests other
             JOIN requests.turn_origins origin ON origin.id = other.turn_origin_id
              AND origin.code IN ('primary', 'primary_first', 'subagent', 'workflow_subagent')
            WHERE other.operator_turn_id = ANY (w.turns)
              AND other.claude_code_agent_id IS NOT DISTINCT FROM w.agent
              AND other.model IS DISTINCT FROM w.model)
       -- A success needs a proven result: the last check after the last change passed, and nobody is known to have
       -- corrected the work. A miss or a correction stands without one.
       AND (stop.loss OR w.outcome <> 'did' OR (
           (w.basis IN ('checked', 'supplied') OR NOT in_file.maybe) AND
           (w.basis NOT IN ('checked','checked_given','checked_absent','other_given','other_absent')
             OR (NOT later.disputed AND last_check.checked_at >= greatest(w.began,assignment.offered_at)))
           AND work.whole AND last_check.exit_code = '0'
           AND NOT EXISTS (
               SELECT 1
                 FROM memory.operator_turns t
                 JOIN memory.turn_verdicts v ON v.id = t.live_verdict_id
                WHERE t.id = ANY (w.turns) AND t.reaction = 'corrected'
                  AND t.outcome_projected_at < $1::timestamptz
                  AND decisions.verdict_writer(coalesce(v.corrected_by, v.model), false) <> 'our_model')))
),
-- Nothing that saw work left out of the evidence may teach. mike's connections use force_custom_plan, so Postgres
-- plans the body of these functions again at every call, about a millisecond each. They run last for that reason:
-- once for each event that is left, and once for each of its lessons.
judged_lessons AS MATERIALIZED (SELECT DISTINCT lesson_id FROM judged),
admitted_lessons AS MATERIALIZED (
    SELECT lesson_id FROM judged_lessons WHERE NOT eval.lesson_has_seen_excluded(lesson_id)
)
SELECT j.lesson_id, j.project_id, j.revision, j.text, j.kind, j.source, j.audience, j.audience_role, j.model,
       j.family, j.cohort, j.at, j.basis, j.outcome
  FROM judged j
  JOIN admitted_lessons USING (lesson_id)
 WHERE NOT eval.has_seen_excluded(j.session_id, j.request_id, j.at)
 ORDER BY j.lesson_id, j.model, j.at, j.request_id
