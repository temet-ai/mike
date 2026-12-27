-- Every model_need outcome can reveal a later miss. The policy counts each family once.
drawn AS MATERIALIZED (
    SELECT DISTINCT ON (d.session_id, d.context_id, d.lesson_id, dice.kind)
           d.id, d.attempt_id, d.lesson_id, d.session_id, d.lesson_revision, d.drawn, d.stage
      FROM decisions.lesson_draws d
     CROSS JOIN LATERAL (
           SELECT CASE WHEN d.stage = 'model_need' THEN 'need:' || d.id
                       WHEN d.stage = 'step' THEN 'step' ELSE 'prompt' END) dice(kind)
     WHERE d.drawn_at >= $1::timestamptz - interval '30 days' AND d.drawn_at < $1::timestamptz
       AND d.stage <> 'legacy'
     ORDER BY d.session_id, d.context_id, d.lesson_id, dice.kind, d.drawn_at, d.id
),
-- Both sides of a draw pass the same tests: the lesson arrived when it was sent, and did not when it was kept
-- back. The moment it is for has to have come up, whatever the session then did, or only the sessions that did
-- it would show. An order that was not carried out then is a miss, and so is a broken ban at any time. Keeping
-- to a ban is only the absence of a call, so it is no success.
tried AS (
    SELECT e.lesson_id, d.session_id, d.attempt_id,
           CASE WHEN d.drawn THEN 'sent' ELSE 'withheld' END AS basis,
           CASE WHEN fix.at IS NOT NULL THEN 'did_then_corrected'
                WHEN o.broke OR NOT o.did OR NOT o.action_succeeded THEN 'missed' ELSE 'did' END AS outcome,
           o.request_id, greatest(o.available_at, o.recorded_at, fix.at) AS at,
           coalesce(o.closed_at, $1::timestamptz) AS had_by, NULL::text AS cue
      FROM drawn d
      JOIN eligible e ON e.lesson_id = d.lesson_id AND e.revision = coalesce(d.lesson_revision, 1)
      JOIN decisions.lesson_draw_outcomes o ON o.draw_id = d.id
      LEFT JOIN LATERAL (
           SELECT max(c.corrected_at) AS at
             FROM memory.supplied_items item
             JOIN decisions.corrected_supplies c ON c.supplied_item_id = item.id
            WHERE item.decision_attempt = d.attempt_id AND item.lesson_id = d.lesson_id
              AND c.corrected_at < $1::timestamptz) fix ON true
     WHERE o.censored IS NULL
       AND o.available_at < $1::timestamptz AND o.recorded_at < $1::timestamptz
       AND o.told IS FALSE AND o.did_before IS FALSE AND o.reached_otherwise IS FALSE
       AND o.delivered IS NOT DISTINCT FROM d.drawn
       -- For model_need the final selection established the opportunity before the draw.
       -- Other stages can include lessons that never applied, so need a separate witness.
       AND (fix.at IS NOT NULL OR o.broke OR (o.orders AND o.did IS NOT NULL
                        AND (o.came_up OR (d.stage = 'model_need' AND o.came_up IS NULL))
                        AND (NOT o.did OR o.action_succeeded IS NOT NULL)
                        AND (o.broke IS NOT NULL OR o.bans IS FALSE)))
),
-- Receipts of lessons that no draw sent, for exactly the words the lesson has now. A supply that does not say
-- which revision it carried counts only for a lesson that was never reworded, and only with the same words.
settled AS MATERIALIZED (
    SELECT e.lesson_id, i.id AS item_id, i.session_id, i.request_id, i.supplied_at, known.verdict,
           CASE WHEN g.followed IS NULL THEN g.evidence ->> 'tool_use_id' END AS before_call,
           regexp_split_to_array(regexp_replace(btrim(g.evidence ->> 'action'), '^~/', ''), '\s+') AS action,
           greatest(g.available_at, g.recorded_at, known.available_at) AS at
      FROM memory.supplied_items i
      JOIN eligible e ON e.lesson_id = i.lesson_id AND e.revision = coalesce(i.lesson_revision, 1)
       AND e.words = regexp_replace(btrim(i.item_text), '\s+', ' ', 'g')
      JOIN decisions.lesson_receipts g ON g.supplied_item_id = i.id
      LEFT JOIN decisions.independent_supply_verdicts known ON known.supplied_item_id = i.id
     WHERE i.item_kind = 'lesson' AND i.route <> 'standing'
       AND i.supplied_at >= $1::timestamptz - interval '30 days' AND i.supplied_at < $1::timestamptz
       AND g.writer = 'session' AND g.exposed_at IS NOT NULL
       AND ((known.verdict = 'used' AND g.action_failed IS FALSE)
            OR known.verdict IN ('came_back', 'ignored', 'corrected_anyway')
            OR (g.unsettled = 'already_doing' AND g.before_supply AND g.action_failed IS NOT TRUE))
       AND NOT EXISTS (SELECT 1 FROM decisions.lesson_draws d
                        WHERE d.attempt_id = i.decision_attempt AND d.lesson_id = i.lesson_id)
),
-- The newest call that worked and had every word of the action, by the agent that got the lesson later. Its own
-- request says which model made it. cue is what a prompt or another note would have to say to give it away.
earlier AS (
    SELECT s.lesson_id, s.session_id, NULL::uuid AS attempt_id, 'earlier' AS basis, 'did' AS outcome,
           done.request_id, s.at, s.supplied_at AS had_by,
           lower(CASE WHEN s.action[1] ~ '[/_]' OR s.action[2] IS NULL OR s.action[2] LIKE '-%' THEN s.action[1]
                      ELSE s.action[1] || ' ' || s.action[2] END) AS cue
      FROM settled s
      JOIN requests.requests carrier ON carrier.id = s.request_id
     CROSS JOIN LATERAL (
           SELECT u.request_id
             FROM tools.uses u
             JOIN requests.requests q ON q.id = u.request_id
             JOIN tools.results back ON back.tool_use_id = u.id
            WHERE u.session_id = s.session_id AND u.request_id < s.request_id
              AND u.created_at >= $1::timestamptz - interval '30 days'
              AND NOT back.is_error
              AND q.claude_code_agent_id IS NOT DISTINCT FROM carrier.claude_code_agent_id
              AND q.operator_turn_id = carrier.operator_turn_id
              AND (s.before_call IS NULL OR u.id::text = s.before_call)
              AND NOT EXISTS (
                  SELECT 1
                    FROM unnest(s.action) part(word)
                   WHERE right(u.tool_name, length(part.word)) <> part.word
                     AND strpos(coalesce(u.input ->> 'command', ''), part.word) = 0)
            ORDER BY u.id DESC
            LIMIT 1) done
     WHERE s.verdict IS NULL AND s.action[1] <> ''
       AND NOT EXISTS (SELECT 1 FROM decisions.corrected_supplies c WHERE c.supplied_item_id = s.item_id)
),
chosen AS (
    SELECT s.lesson_id, s.session_id, NULL::uuid AS attempt_id, 'supplied' AS basis,
           CASE s.verdict WHEN 'used' THEN 'did' WHEN 'came_back' THEN 'did_then_corrected'
                          WHEN 'ignored' THEN 'missed' ELSE 'missed_then_corrected' END AS outcome,
           s.request_id, s.at, s.supplied_at AS had_by, NULL::text AS cue
      FROM settled s
     WHERE s.verdict IS NOT NULL AND s.at < $1::timestamptz
),
-- A correction, or something a session found it had left out, that led back to a lesson that was already there.
-- Whether the session had the lesson is looked up below. Verdicts of mike's own model do not count.
said_again AS (
    SELECT e.lesson_id, t.session_id, NULL::uuid AS attempt_id, 'said_again' AS basis,
           'missed_then_corrected' AS outcome, t.start_request_id AS request_id, p.created_at AS at,
           t.closed_at AS had_by, NULL::text AS cue
      FROM memory.lesson_proposal_evidence p
      JOIN eligible e ON e.lesson_id = p.lesson_id
      JOIN memory.operator_turns t ON t.id = p.operator_turn_id AND t.created_at > e.created_at
      LEFT JOIN memory.turn_verdicts v ON v.id = p.verdict_id
      LEFT JOIN memory.interjection_kinds_v typed ON typed.id = p.interjection_id
     WHERE p.created_at >= $1::timestamptz - interval '30 days' AND p.created_at < $1::timestamptz
       AND CASE WHEN p.verdict_id IS NOT NULL
                THEN decisions.verdict_writer(coalesce(v.corrected_by, v.model), false) <> 'our_model'
                WHEN p.interjection_id IS NOT NULL THEN typed.refuted_by IS NULL
                ELSE p.finish_check_turn_id IS NOT NULL END
),
-- An ordinary delivery with no named action can still identify a task whose
-- result is measurable. A check here establishes feasibility for a trial only.
measurable AS (
    SELECT e.lesson_id,i.session_id,NULL::uuid AS attempt_id,'checked' AS basis,'did' AS outcome,
           i.request_id,g.available_at AS at,g.exposed_at AS had_by,NULL::text AS cue
      FROM memory.supplied_items i
      JOIN eligible e ON e.lesson_id=i.lesson_id AND e.revision=coalesce(i.lesson_revision,1)
       AND e.words=regexp_replace(btrim(i.item_text),'\s+',' ','g')
      JOIN decisions.lesson_receipts g ON g.supplied_item_id=i.id
     WHERE i.item_kind='lesson' AND i.route <> 'standing' AND coalesce(i.chance, 1) = 1
       AND i.supplied_at >= $1::timestamptz - interval '30 days' AND i.supplied_at < $1
       AND g.unsettled='no_checkable_action' AND g.writer='session' AND g.exposed_at < $1
       AND g.recorded_at < $1 AND g.available_at < $1
       AND NOT EXISTS (SELECT 1 FROM decisions.corrected_supplies c WHERE c.supplied_item_id=i.id)
       AND NOT EXISTS (SELECT 1 FROM decisions.lesson_draws d WHERE d.lesson_id=i.lesson_id AND d.session_id=i.session_id)
),
-- Use the same endpoint for both randomized arms when there is no named
-- action. A failed final check or a later correction stops the experiment.
-- Role-specific comparisons stay out of the general population.
compared AS (
    SELECT e.lesson_id,d.session_id,d.attempt_id,
           CASE WHEN d.drawn THEN 'checked_given' ELSE 'checked_absent' END AS basis,
           CASE WHEN EXISTS (
               SELECT 1 FROM memory.supplied_items i JOIN decisions.corrected_supplies c
                  ON c.supplied_item_id=i.id WHERE i.decision_attempt=d.attempt_id AND i.lesson_id=d.lesson_id
                  AND c.corrected_at < $1) THEN 'did_then_corrected' ELSE 'did' END AS outcome,
           o.request_id,greatest(o.available_at,o.recorded_at) AS at,o.closed_at AS had_by,NULL::text AS cue
      FROM drawn d
      JOIN eligible e ON e.lesson_id=d.lesson_id AND e.revision=d.lesson_revision
      JOIN decisions.lesson_draw_outcomes o ON o.draw_id=d.id
     WHERE d.stage='model_need' AND o.censored='nothing_to_check'
       AND o.closed_at < $1 AND o.recorded_at < $1 AND o.available_at < $1
       AND o.delivered=d.drawn AND o.reached_otherwise IS FALSE
       AND NOT EXISTS (SELECT 1 FROM jsonb_to_recordset($2::jsonb) a(lesson_id bigint,session_id bigint)
                       WHERE a.lesson_id=d.lesson_id AND a.session_id=d.session_id)
),
-- Role-specific observations are rechecked against the same
-- current revision, project, actor and outcome filters as named actions.
observed AS (
    SELECT e.lesson_id, q.session_id, x.attempt_id, x.basis, x.outcome, q.id AS request_id,
           x.at, x.had_by, x.cue
      FROM jsonb_to_recordset($2::jsonb) x(lesson_id bigint, revision int, request_id bigint,
             attempt_id uuid, basis text, outcome text, at timestamptz, had_by timestamptz, cue text)
      JOIN eligible e ON e.lesson_id = x.lesson_id AND e.revision = x.revision
      JOIN requests.requests q ON q.id = x.request_id
     WHERE x.at < $1 AND q.created_at >= e.created_at
),
events AS MATERIALIZED (
    SELECT * FROM observed
    UNION ALL SELECT m.* FROM measurable m WHERE NOT EXISTS (
        SELECT 1 FROM observed o WHERE o.lesson_id=m.lesson_id AND o.session_id=m.session_id)
    UNION ALL SELECT * FROM compared
    UNION ALL SELECT a.* FROM tried a WHERE a.outcome <> 'did' OR NOT EXISTS (
        SELECT 1 FROM observed o WHERE o.lesson_id=a.lesson_id AND o.session_id=a.session_id)
    UNION ALL SELECT * FROM chosen
    UNION ALL SELECT * FROM earlier WHERE at < $1::timestamptz
    UNION ALL SELECT * FROM said_again
),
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
admitted AS MATERIALIZED (
    SELECT ev.* FROM events ev
     WHERE NOT eval.has_seen_excluded(ev.session_id, ev.request_id, ev.at)
       AND NOT eval.lesson_has_seen_excluded(ev.lesson_id)
),
-- The work around the event: the turn of its request and the machine turns after it.
placed AS MATERIALIZED (
    SELECT ev.*, e.project_id, e.revision, e.text, e.kind, e.source, e.audience, e.audience_role, e.named_file, e.words,
           q.model, CASE WHEN ev.basis='checked' THEN ev.had_by ELSE q.created_at END AS began, q.claude_code_agent_id AS agent,
           array_append(f.reply_window_segment_ids, t.id) AS turns
      FROM admitted ev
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
 )
SELECT w.lesson_id, w.project_id, w.revision, w.text, w.kind, w.source, w.audience, w.audience_role, w.model,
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
 ORDER BY w.lesson_id, w.model, w.at, w.request_id
