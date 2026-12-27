-- #718: lesson selection learns from what sessions did, for the lessons mike kept back too, and nobody has to
-- label a session for it.
--
-- Until now only a lesson that went out had a receipt. One that was held, or whose moment had not come, showed
-- nothing unless a draw sent it, so a wrong hold was hardly ever found. Every lesson that a live decision kept
-- back is now read from the same window and by the same rule as one that was sent, without a draw.
SET LOCAL lock_timeout = '2s';

INSERT INTO decisions.lesson_receipt_sources (source, observes) VALUES
    ('lesson_action_v2',
     'As lesson_action_v1. The moment that decides whether a lesson could show either answer can also stand at the end of its first sentence.'),
    ('lesson_moment_v2',
     'As lesson_moment_v1, and also for a moment at the end of the first sentence ("run the check before pushing"), a commit, a review and a new issue. Only a command that does it counts: no help, dry run, abort, removal or script that only looks at a deploy, and a fleet_commit is a commit and no proof of a push. Whatever is not sure gives no answer. A clause with a condition beside its moment can only show that the moment never came.');

-- A push or commit can come from a script, so that its command does not show it. The change record then names the
-- tool call that made it, and that call is the proof. What counts is said once, here: a receipt that rests on an
-- event which is no longer in this view is read again.
CREATE VIEW decisions.proven_git_moves AS
SELECT e.id AS event_id, e.kind, e.session_id, u.id AS tool_use_id, e.at
  FROM workspace.change_events e
  JOIN tools.uses u
    ON u.id = CASE WHEN e.detail ->> 'named_by_tool_use_id' ~ '^[0-9]{1,18}$'
                   THEN (e.detail ->> 'named_by_tool_use_id')::bigint END
   AND u.session_id = e.session_id AND u.created_at <= e.at
 WHERE e.kind IN ('push', 'commit')
   AND e.detail ->> 'author' = 'shell'
   AND coalesce(e.detail ->> 'inferred', 'false') = 'false'
   AND CASE e.kind
       WHEN 'push' THEN e.detail ->> 'proven_by' = 'push_output'
       ELSE coalesce(u.input ->> 'command', '') !~ '\m(am|cherry-pick|fetch|merge|pull|rebase|reset|revert)\M' END
 UNION ALL
SELECT e.id, e.kind, e.session_id, u.id, e.at
  FROM workspace.change_events e
  JOIN tools.uses u
    ON u.session_id = e.session_id AND u.tool_name LIKE '%fleet\_commit' AND u.created_at <= e.at
  JOIN tools.results r
    ON r.session_id = u.session_id AND r.tool_use_id = u.id AND r.is_error IS NOT TRUE
 CROSS JOIN LATERAL (SELECT replace(r.content::text, '\"', '"') AS said) answer
 WHERE e.kind = 'push'
   AND e.detail ->> 'author' = 'fleet_seat_trailer'
   AND e.detail ->> 'new' ~ '^[0-9a-f]{40}$'
   AND strpos(answer.said, '"sha":"' || (e.detail ->> 'new') || '"') > 0
   AND strpos(answer.said, '"pushed":true') > 0;

COMMENT ON VIEW decisions.proven_git_moves IS
    'The pushes and commits of workspace.change_events that lead back to one tool call of the same session, made no later than the event. A push needs git''s own output that reports the pushed commit, or the answer of that session''s fleet_commit that names the same commit and says it was pushed: a trailer alone says who wrote a commit, not who pushed it. A commit that came with a pull, merge, rebase or the like is not one the session made. An author that a model chose or that was inferred has no call to show and is not here.';

-- One place says what a hold is. The sweep and everything that learns from it read it here each time, so a
-- delivery that is only reported later takes the case back.
CREATE VIEW decisions.lesson_holds AS
SELECT n.id AS item_id, n.question_key, o.id AS opportunity_id, o.variant, o.session_id, a.id AS attempt_id,
       a.asked_at, e.action, q.id AS request_id, q.operator_turn_id AS turn_id,
       q.claude_code_agent_id AS agent, q.created_at AS began_at, about.lesson_id, about.lesson_revision
  FROM decisions.opportunities o
  JOIN decisions.attempts a ON a.opportunity_id = o.id AND a.role = 'active' AND a.outcome = 'answered'
  JOIN decisions.attempt_requests asked_for ON asked_for.attempt_id = a.id
  JOIN requests.requests q ON q.id = asked_for.request_id AND q.session_id = o.session_id
  JOIN decisions.items n ON n.opportunity_id = o.id AND n.left_out_by IS NULL
  JOIN decisions.effects e
    ON e.attempt_id = a.id AND e.item_id = n.id AND e.consumer = 'lesson_supply'
   AND e.action IN ('held', 'not_yet') AND e.failure IS NULL AND e.overridden_by IS NULL
 CROSS JOIN LATERAL (
       SELECT CASE WHEN n.question_key ~ '^(lesson|step)_[0-9]{1,18}$'
                   THEN split_part(n.question_key, '_', 2)::bigint END AS lesson_id,
              CASE WHEN n.item_revision ~ '^[0-9]{1,9}$' THEN n.item_revision::integer END AS lesson_revision
       ) about
  LEFT JOIN memory.operator_turns turn ON turn.id = q.operator_turn_id
  LEFT JOIN memory.turn_facts f ON f.operator_turn_id = q.operator_turn_id
  LEFT JOIN requests.requests next ON next.id = f.next_genuine_request_id
 WHERE o.point = 'lesson_supply' AND o.origin = 'live'
   AND about.lesson_id IS NOT NULL AND about.lesson_revision IS NOT NULL
   AND NOT EXISTS (
       SELECT 1 FROM decisions.attempts other
        WHERE other.opportunity_id = o.id AND other.role = 'active' AND other.id <> a.id)
   AND NOT EXISTS (
       SELECT 1 FROM decisions.effects sent WHERE sent.item_id = n.id AND sent.action = 'sent')
   AND NOT EXISTS (
       SELECT 1
         FROM memory.supplied_items i
         JOIN requests.requests c ON c.id = i.request_id
        WHERE i.session_id = o.session_id AND i.lesson_id = about.lesson_id
          AND c.claude_code_agent_id IS NOT DISTINCT FROM q.claude_code_agent_id
          AND (c.operator_turn_id = q.operator_turn_id
               OR c.operator_turn_id = ANY (f.reply_window_segment_ids)))
   AND NOT EXISTS (
       SELECT 1
         FROM decisions.opportunities later
         JOIN decisions.items m
           ON m.opportunity_id = later.id
          AND m.question_key IN ('lesson_' || about.lesson_id, 'step_' || about.lesson_id)
         JOIN decisions.effects sent ON sent.item_id = m.id AND sent.action = 'sent'
         JOIN decisions.attempts b ON b.id = sent.attempt_id
         LEFT JOIN decisions.attempt_requests linked ON linked.attempt_id = b.id
         LEFT JOIN requests.requests c ON c.id = linked.request_id
        WHERE later.point = 'lesson_supply' AND later.session_id = o.session_id
          AND CASE WHEN c.id IS NULL
                   THEN b.asked_at >= turn.created_at AND (next.id IS NULL OR b.asked_at < next.created_at)
                   ELSE c.claude_code_agent_id IS NOT DISTINCT FROM q.claude_code_agent_id
                        AND (c.operator_turn_id = q.operator_turn_id
                             OR c.operator_turn_id = ANY (f.reply_window_segment_ids)) END);

COMMENT ON VIEW decisions.lesson_holds IS
    'The lessons that a live decision kept back for sure, one row per item. The model answered, its only active attempt says held or not_yet without a fault or an override, and nothing says that the lesson got to that agent before the operator''s next message: no supply, and no other decision that meant to send it. A decision that meant to send it and names no request is taken for one of the window. A lesson left out before the question, one without an answer in time and one whose words or fate are not known are no hold and are not here.';

CREATE TABLE decisions.lesson_candidate_receipts (
    item_id bigint PRIMARY KEY REFERENCES decisions.items (id) ON DELETE CASCADE,
    revision integer NOT NULL CHECK (revision > 0),
    lesson_id bigint NOT NULL REFERENCES memory.lessons (id) ON DELETE CASCADE,
    lesson_revision integer NOT NULL,
    session_id bigint NOT NULL REFERENCES sessions.sessions (id) ON DELETE CASCADE,
    request_id bigint NOT NULL REFERENCES requests.requests (id) ON DELETE CASCADE,
    applicable boolean,
    both_ways boolean,
    unsettled text CHECK (unsettled IN ('no_capture', 'no_checkable_action', 'conflict', 'opportunity_unclear',
        'text_changed')),
    writer text NOT NULL DEFAULT 'session' CHECK (writer = 'session'),
    source text NOT NULL REFERENCES decisions.lesson_receipt_sources (source),
    source_key text NOT NULL,
    evidence jsonb NOT NULL DEFAULT '{}'::jsonb,
    available_at timestamptz NOT NULL,
    recorded_at timestamptz NOT NULL,
    checked_at timestamptz NOT NULL,
    CONSTRAINT lesson_candidate_receipts_settled_or_not CHECK ((applicable IS NULL) = (unsettled IS NOT NULL))
);

CREATE INDEX idx_lesson_candidate_receipts_lesson ON decisions.lesson_candidate_receipts (lesson_id);
CREATE INDEX idx_lesson_candidate_receipts_session ON decisions.lesson_candidate_receipts (session_id);
CREATE INDEX idx_lesson_candidate_receipts_request ON decisions.lesson_candidate_receipts (request_id);
CREATE INDEX idx_lesson_candidate_receipts_recorded ON decisions.lesson_candidate_receipts (recorded_at);

COMMENT ON TABLE decisions.lesson_candidate_receipts IS
    'Whether a lesson that mike kept back came up all the same, read from the session''s own tool calls and prompts. One row per item that was in decisions.lesson_holds when it was read, settled or not. Read it together with that view: a delivery can be reported later. It never says that a lesson was used or ignored: the session did not see it. A NULL applicable is a mask, never a no; unsettled says what is missing.';
COMMENT ON COLUMN decisions.lesson_candidate_receipts.applicable IS
    'true: the session ran the command the lesson names or came to its moment. false: the window is whole and its moment came up in no prompt and no tool call.';
COMMENT ON COLUMN decisions.lesson_candidate_receipts.both_ways IS
    'As decisions.lesson_receipts.both_ways: only where it is true may applicable teach whether a lesson applies.';
COMMENT ON COLUMN decisions.lesson_candidate_receipts.unsettled IS
    'text_changed: the lesson says something else by now, and what it said is not kept. The others as in decisions.lesson_receipts.';
COMMENT ON COLUMN decisions.lesson_candidate_receipts.available_at IS
    'When the receipt could first be used, as in decisions.lesson_receipts.';

-- Neither source stands for the whole point. Both arms are read alike, but only for a lesson whose text names
-- something that code can see, and most lessons do not.
INSERT INTO decisions.learning_sources
       (point, axis, source, version, writer, role, observes, reason, whole_point) VALUES
    ('lesson_supply', '*', 'lesson_kept_back', 1, 'session', 'fit',
     'Whether a lesson that a prompt was not given came up all the same before the operator''s next message, read from the session''s own tool calls in decisions.lesson_candidate_receipts. It never says that the lesson was used.',
     'Every lesson in decisions.lesson_holds is read, without a draw. Only a lesson whose text could have shown either answer counts, so it does not stand for every lesson.',
     false),
    ('lesson_supply', 'step_*', 'lesson_step_moment', 1, 'session', 'fit',
     'After a tool step the lesson went out, and from there on a tool call was the lesson''s very moment (true), or in the whole window that moment came up nowhere (false).',
     'The moment is not what the lesson orders, so being told cannot bring it about. Only a lesson with a moment that a tool call can show counts, so it does not stand for every step.',
     false),
    ('lesson_supply', 'step_*', 'lesson_step_kept_back', 1, 'session', 'fit',
     'The same for a lesson that was kept back after a tool step.',
     'It shows the wrong holds that a sent lesson cannot. It does not stand for every step either.',
     false),
    ('supply_verdict', 'situation_met', 'lesson_moment_came', 1, 'session', 'fit',
     'A tool call after the lesson arrived was the lesson''s very moment (true), or in the whole window that moment came up in no prompt and no tool call (false).',
     'The moment is not what the lesson orders: a session that ran the lint it was told to run, and never deployed, did not come to the deploy. Only a lesson with a moment that a tool call can show counts, so it does not stand for every supply.',
     false),
    ('lesson_supply', 'situation_*', 'lesson_situation_receipt', 1, 'session', 'fit',
     'After a prompt the lesson was sent for its situation, and from there on a tool call was that very moment (true), or in the whole window the moment came up nowhere (false).',
     'The question asks whether the work comes to that situation. That the session ran what the lesson orders does not count: it may have done so because it was told. Sent lessons only, and only those with a moment that a tool call can show.',
     false),
    ('lesson_supply', 'situation_*', 'lesson_situation_kept_back', 1, 'session', 'fit',
     'The same for a lesson that was kept back.',
     'It shows the wrong holds that lesson_situation_receipt cannot. Only a lesson whose text could have shown either answer counts, so it does not stand for every prompt.',
     false),
    ('lesson_supply', 'lesson_*', 'lesson_about_receipt', 1, 'session', 'fit',
     'Whether the work after the prompt touched what a sent lesson is about. true: a tool call was its very moment, or the session ran what it bans, or what it orders without the lesson being the reason. false: in a whole window with tool calls neither its moment nor anything it names came up in a prompt or a call.',
     'Fit only. A session that ran what the lesson had just told it gives nothing. false needs that no name of the lesson is in the prompt, which the question shows too, so these are the easy ones. Only a lesson with an exact moment that names something counts.',
     false),
    ('lesson_supply', 'lesson_*', 'lesson_about_kept_back', 1, 'session', 'fit',
     'The same for a lesson that was kept back, which cannot have made the session do anything.',
     'Fit only, for the same reason.',
     false),
    ('supply_verdict', 'acted_on_memory', 'lesson_followed', 1, 'session', 'fit',
     'The lesson orders one command before one moment. true: the session ran it after the lesson arrived. false: the moment passed, and neither that command nor anything else the lesson names is in a prompt or a call of the whole window, nor in the replies that the question shows.',
     'Fit only: the lesson could have shown either answer, but few can. A session family that already gave a test-only example of lesson_action gives none here, so what was held out stays held out.',
     false),
    ('supply_verdict', 'next_message_corrects_memory', 'lesson_ordered_again', 1, 'operator', 'fit',
     'In his next message the operator himself orders the very command that the lesson orders, or bans the one it bans. The first prompt did not name it, and the session had come to the lesson''s moment without it, or had run what it bans (true).',
     'Fit only, no direct fact: it is read from the very message the question shows, and an order can also be the next step. It never says false.',
     false),
    ('supply_verdict', 'next_message_corrects_memory', 'next_message_only_approves', 1, 'operator', 'fit',
     'His whole next message is a word of approval, such as "yes" or "go ahead" (false).',
     'Weak: it holds no correction of anything, and says nothing about whether he accepts this lesson. It is no direct fact and stands for the easiest messages only.',
     false)
ON CONFLICT (point, axis, source) DO UPDATE
   SET version = EXCLUDED.version, writer = EXCLUDED.writer, role = EXCLUDED.role,
       observes = EXCLUDED.observes, reason = EXCLUDED.reason, whole_point = EXCLUDED.whole_point;

UPDATE decisions.learning_sources
   SET reason = 'A hint and no direct fact: the session may have run the command only because the lesson had just told it to. Used where the moment itself cannot be seen; lesson_step_moment has the others.'
 WHERE point = 'lesson_supply' AND source = 'lesson_step_receipt';
UPDATE decisions.learning_sources
   SET reason = 'A receipt says whether the lesson came up and whether it was followed. Lessons that mike held are read by lesson_kept_back.'
 WHERE point = 'lesson_supply' AND source = 'lesson_receipt';

-- 0.35 is COMES_UP_AT in lesson_situation.rs: a lesson for one situation goes out from there on. 0.5 is FLOOR in
-- reminders/supply_floor/compose.rs: below it a lesson is not about the work and is held.
INSERT INTO decisions.learning_policies (point, axis, protected, error_costs, cutoffs) VALUES
    ('lesson_supply', 'situation_*', ARRAY['true'], '{"true": 2}', '{"true": 0.35, "false": 0.65}'),
    ('lesson_supply', 'lesson_*', ARRAY['true'], '{"true": 2}', '{"true": 0.5, "false": 0.5}')
ON CONFLICT (point, axis) DO UPDATE
   SET protected = EXCLUDED.protected, error_costs = EXCLUDED.error_costs, cutoffs = EXCLUDED.cutoffs;

UPDATE decisions.learning_sources
   SET reason = 'A hint and no direct fact: a session that ran what the lesson orders need not have come to the situation it is for. Used where the moment itself cannot be seen; lesson_moment_came has the others.'
 WHERE point = 'supply_verdict' AND source = 'lesson_applied';

-- The cases of a fit that stayed back are listed as the negative of their item id: a supply and an item can have
-- the same number.
COMMENT ON COLUMN memory.lesson_selection_evidence.item_id IS
    'memory.supplied_items.id, or the negative of decisions.lesson_candidate_receipts.item_id for a lesson that stayed back.';

CREATE OR REPLACE FUNCTION memory.lesson_fit_sees_excluded(of_fit bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT memory.lesson_receipts_see_excluded(f.known_at, f.exclusions_known)
           OR EXISTS (
                 SELECT 1
                   FROM memory.lesson_selection_evidence e
                   JOIN decisions.lesson_candidate_receipts g ON g.item_id = -e.item_id
                  WHERE e.fit_id = f.id AND e.item_id < 0
                    AND (eval.has_seen_excluded(g.session_id, g.request_id, g.available_at, f.exclusions_known)
                         OR eval.lesson_has_seen_excluded(g.lesson_id, f.exclusions_known)))
      FROM memory.lesson_selection_fits f
     WHERE f.id = of_fit
$$;

-- The same checks as before. A receipt of a later version of the two extractors counts too.
CREATE OR REPLACE VIEW decisions.lesson_comparison_scope AS
SELECT e.id,
       CASE
       WHEN decisions.learning_example_stands(e.id) IS NOT TRUE THEN 'source_withdrawn'
       WHEN (sess.kind IN ('interactive', 'stage', 'unknown', 'codex', 'fleet_seat')
             AND project.id IS NOT NULL AND project.merged_into_id IS NULL) IS NOT TRUE THEN 'session_out_of_scope'
       WHEN (e.group_key = decisions.learning_group(e.session_id)) IS NOT TRUE THEN 'session_family_changed'
       WHEN (i.item_kind = 'lesson' AND i.supplied_at <= e.decided_at) IS NOT TRUE THEN 'supply_changed'
       WHEN (r.project_id = t.project_id AND r.claude_code_agent_id IS NULL
             AND f.operator_turn_id IS NOT NULL) IS NOT TRUE THEN 'turn_unknown'
       WHEN eval.is_excluded(t.session_id, t.id) IS NOT FALSE THEN 'turn_left_out'
       WHEN (f.prompt_kind_at_close = f.prompt_kind) IS NOT TRUE THEN 'prompt_reclassified'
       WHEN ((t.opened_by = 'operator' AND f.prompt_kind = 'genuine')
             OR (t.opened_by = 'launcher' AND f.prompt_kind = 'launcher')) IS NOT TRUE THEN 'prompt_origin'
       WHEN (f.reclassified_at IS NULL OR f.reclassified_at <= e.created_at) IS NOT TRUE THEN 'turn_facts_changed'
       WHEN (prompt.id IS NOT NULL AND origin.code IN ('primary', 'primary_first')) IS NOT TRUE
           THEN 'prompt_changed'
       WHEN (l.text = i.item_text AND coalesce(i.lesson_revision, 1) = l.revision
             AND decisions.learning_origin_now('lesson', i.lesson_id::text) IS NOT NULL) IS NOT TRUE
           THEN 'lesson_changed'
       WHEN (l.retired_at IS NULL AND l.archived_at IS NULL
             AND (l.expires_at IS NULL OR l.expires_at > now())) IS NOT TRUE THEN 'lesson_retired'
       WHEN (l.project_id IS NULL OR l.project_id = t.project_id) IS NOT TRUE THEN 'lesson_of_another_project'
       WHEN (i.route <> 'standing' AND i.supplied_at = e.decided_at
             AND i.chosen_by IS DISTINCT FROM 'step' AND i.given_at IS DISTINCT FROM 'step'
             AND NOT EXISTS (SELECT FROM decisions.lesson_draws d
                              WHERE d.attempt_id = i.decision_attempt AND d.lesson_id = i.lesson_id
                                AND d.stage = 'match')
             AND (i.decision_known OR (i.decision_known IS NULL
                  AND (coalesce(i.chance, 1) >= 1 OR i.decision_attempt IS NOT NULL)))
             AND (i.chance IS NULL OR (i.chance > 0 AND i.chance <= 1))) IS NOT TRUE THEN 'supply_not_a_choice'
       WHEN (g.writer = 'session' AND g.source_key = e.source_key AND g.available_at = e.available_at
             AND g.recorded_at <= e.created_at AND g.exposed_at <= g.available_at
             AND g.source ~ '^lesson_(action|moment)_v[0-9]+$'
             AND EXISTS (
                 SELECT FROM requests.requests seen
                 JOIN requests.statuses st ON st.id = seen.status_id AND st.code = 'complete'
                 WHERE seen.session_id = e.session_id AND seen.created_at = g.exposed_at
                   AND seen.id >= i.request_id AND seen.claude_code_agent_id IS NULL
                   AND (seen.operator_turn_id = t.id OR seen.operator_turn_id = ANY(f.reply_window_segment_ids)))
             AND ((g.source LIKE 'lesson\_moment\_v%' AND g.source_key = 'turn:' || t.id) OR EXISTS (
                 SELECT FROM tools.uses u
                 JOIN requests.requests q ON q.id = u.request_id AND q.session_id = u.session_id
                 WHERE u.id = (substring(g.source_key FROM '^tool:([0-9]+)$'))::bigint
                   AND u.session_id = e.session_id AND q.claude_code_agent_id IS NULL
                   AND u.created_at BETWEEN g.exposed_at AND g.available_at
                   AND (q.operator_turn_id = t.id OR q.operator_turn_id = ANY(f.reply_window_segment_ids)))))
            IS NOT TRUE THEN 'receipt_unproven'
       WHEN (CASE WHEN e.axis = 'used' THEN
                      g.verdict IN ('used', 'ignored') AND (g.verdict = 'used')::text = e.target
                  ELSE g.both_ways AND g.applicable::text = e.target END
             AND (v.hand_verdict IS NULL OR
                  (g.applicable = (v.hand_verdict <> 'not_applicable')
                   AND (g.verdict IS NULL OR g.verdict = 'not_applicable'
                        OR g.verdict = CASE v.hand_verdict WHEN 'came_back' THEN 'used'
                            WHEN 'corrected_anyway' THEN 'ignored' ELSE v.hand_verdict END))))
            IS NOT TRUE THEN 'receipt_disputed'
       END AS reason
  FROM decisions.learning_evidence e
  LEFT JOIN sessions.sessions sess ON sess.id = e.session_id
  LEFT JOIN projects.projects project ON project.id = sess.project_id
  LEFT JOIN memory.supplied_items i ON i.session_id = e.session_id
       AND i.id = (substring(e.item_key FROM '^supplied_item:([0-9]+)$'))::bigint
  LEFT JOIN decisions.lesson_receipts g ON g.supplied_item_id = i.id
  LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
  LEFT JOIN memory.lessons l ON l.id = i.lesson_id
  LEFT JOIN requests.requests r ON r.id = i.request_id AND r.session_id = e.session_id
       AND r.created_at <= e.decided_at
  LEFT JOIN memory.operator_turns t ON t.id = r.operator_turn_id AND t.session_id = e.session_id
       AND t.project_id = sess.project_id AND t.created_at <= e.decided_at
  LEFT JOIN memory.turn_facts f ON f.operator_turn_id = t.id AND f.session_id = t.session_id
  LEFT JOIN requests.requests prompt ON prompt.id = t.start_request_id
       AND prompt.session_id = t.session_id AND prompt.project_id = t.project_id
       AND prompt.operator_turn_id = t.id AND prompt.created_at <= e.decided_at
       AND prompt.claude_code_agent_id IS NULL AND prompt.human_prompt = t.user_prompt
  LEFT JOIN requests.turn_origins origin ON origin.id = prompt.turn_origin_id
 WHERE e.point = 'lesson_supply' AND e.variant = 'lesson_selection_v1' AND e.source = 'lesson_receipt';
