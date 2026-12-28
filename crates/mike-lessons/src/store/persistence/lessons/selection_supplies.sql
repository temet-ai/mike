-- Every lesson that a prompt was given and that a receipt settled at any time, with what mike knew when
-- it was given. $1 pins the receipts, $2 is the embedder of record and $3 its model. Session families
-- kept back for evaluation are left out here, so that they reach neither a fit nor a lesson's history.
-- So is a supply once anything its session had seen by the time its receipt settled is left out
-- (eval.has_seen_excluded): the earlier ask and answer, the vectors and the numbers kept at the decision may
-- hold it, and a part of a kept number cannot be taken out again.
-- A lesson that says something else by now, or that came from a session or turn that is left out, is no
-- longer the lesson that was judged. Blanks do not make other words. turns: every turn the inputs came from.
-- A worked example goes out by its own rules and no fit decides about one, so it teaches none. Its supplies
-- and receipts are kept like those of any lesson.
-- lesson_row: the lesson with the digest of its words in this snapshot, for the stored examples.
-- A lesson in the rules file ('standing') is in front of every session, so it says nothing about choice.
-- One given after a tool step ('step') answered another question than what a prompt needs, and one that
-- matched its prompt too weakly and went out by a draw ('match') is never put to a fit. One that was chosen and
-- that a draw could keep back ('model_need') has a chance below 1 too, which a fit would read as a held lesson.
-- place_score and match_score are what the caller ranked the lessons of a prompt by: the first where a
-- lesson had been useful in such a situation before, then the match with the prompt.
-- A supply counts when one decision is known to have sent exactly these words with a prompt. Rows from before
-- supplies said so (decision_known IS NULL) count by the older rule.
-- kept_back_are_read: the decision that sent it is a live one, so the lessons it kept back are read as well
-- (selection_kept_back.sql) and a drawn lesson does not have to stand for them.
-- stayed_back: no supply, but a lesson that an old decision kept back (decisions.past_lesson_holds). What it saw was
-- not kept, so its inputs are worked out like those of an old supply. Its id is the item's, below zero. A lesson
-- counts once for a turn, with its first decision there. Its receipt says whether it applied, or a session read it
-- (decisions.lesson_readings).
-- asked_request: the request as the decision itself was given it, where one decision on record settles that. A turn's
-- prompt also holds the line a program puts before a message, and what is cleaned off it now need not be what was
-- cleaned off then. The decision is the one the supply names, or for older ones the one that
-- decisions.past_lesson_requests names for the same turn and agent, never one found by time. It must have put this
-- lesson with these words, its text must stand whole in the turn's own prompt, and nothing of it may be cut, missing
-- or withdrawn. In every other case it is NULL and the prompt is cleaned as before, but where that cleaning takes the
-- paragraph the prompt opens with, what was asked is not known: the case trains nothing (Supply::request_is_lost) and
-- its receipt still counts in the lesson's record.
WITH settled AS MATERIALIZED (
    SELECT g.supplied_item_id AS item_id, max(g.available_at) AS at
      FROM decisions.lesson_receipt_log g
     WHERE g.recorded_at <= $1
       AND ((g.both_ways AND g.applicable IS NOT NULL) OR g.verdict IN ('used', 'ignored'))
       AND g.writer IN ('operator', 'git', 'session', 'code')
     GROUP BY g.supplied_item_id
),
stayed_back AS MATERIALIZED (
    SELECT DISTINCT ON (h.session_id, h.turn_id, h.lesson_id)
           h.item_id, h.lesson_id, h.session_id, h.request_id, h.attempt_id, h.asked_at,
           g.available_at, g.both_ways AND g.applicable IS NOT NULL AS is_settled
      FROM decisions.lesson_candidate_receipts g
      JOIN decisions.past_lesson_holds h ON h.item_id = g.item_id
     WHERE g.recorded_at <= $1
     ORDER BY h.session_id, h.turn_id, h.lesson_id, h.asked_at, h.item_id
),
told AS MATERIALIZED (
    SELECT b.item_id, b.lesson_id, b.session_id, b.request_id, b.attempt_id, b.asked_at, b.available_at
      FROM stayed_back b
     WHERE b.is_settled
     UNION ALL
    SELECT r.item_id, r.lesson_id, r.session_id, r.request_id, r.attempt_id, r.asked_at, r.known_at
      FROM decisions.lesson_readings r
     WHERE NOT r.is_live AND r.known_at <= $1
),
given AS MATERIALIZED (
    SELECT i.id AS item_id, i.lesson_id, i.session_id, i.request_id, i.supplied_at, i.item_text,
           coalesce(i.chance, 1) AS chance, i.decision_attempt, i.score::float8 AS match_score,
           CASE WHEN i.chosen_by = 'situation' THEN i.situation_score::float8 END AS place_score,
           coalesce(i.decision_known, false) AS kept_back_are_read, false AS stayed_back
      FROM settled
      JOIN memory.supplied_items i ON i.id = settled.item_id
      JOIN memory.lessons rule ON rule.id = i.lesson_id
      JOIN memory.lesson_sources src ON src.id = rule.source_id
     WHERE i.item_kind = 'lesson'
       AND src.code <> 'worked_example'
       AND coalesce(rule.topic, '') NOT LIKE 'technique:%'
       AND regexp_replace(btrim(i.item_text), '\s+', ' ', 'g')
           = regexp_replace(btrim(rule.text), '\s+', ' ', 'g')
       AND decisions.learning_origin_now('lesson', rule.id::text) IS NOT NULL
       AND NOT eval.lesson_has_seen_excluded(rule.id)
       AND NOT eval.has_seen_excluded(i.session_id, i.request_id, settled.at)
       AND i.route <> 'standing'
       AND i.chosen_by IS DISTINCT FROM 'step'
       AND NOT EXISTS (
           SELECT 1 FROM decisions.lesson_draws d
            WHERE d.attempt_id = i.decision_attempt AND d.lesson_id = i.lesson_id
              AND d.stage IN ('match', 'model_need'))
       AND i.given_at IS DISTINCT FROM 'step'
       AND (i.decision_known
            OR (i.decision_known IS NULL
                AND (coalesce(i.chance, 1) >= 1 OR i.decision_attempt IS NOT NULL)))
     UNION ALL
    SELECT -k.item_id, k.lesson_id, k.session_id, k.request_id, k.asked_at, rule.text,
           1, k.attempt_id, NULL, NULL, true, true
      FROM told k
      JOIN memory.lessons rule ON rule.id = k.lesson_id
      JOIN memory.lesson_sources src ON src.id = rule.source_id
     WHERE src.code <> 'worked_example'
       AND coalesce(rule.topic, '') NOT LIKE 'technique:%'
       AND decisions.learning_origin_now('lesson', rule.id::text) IS NOT NULL
       AND NOT eval.lesson_has_seen_excluded(rule.id)
       AND NOT eval.has_seen_excluded(k.session_id, k.request_id, k.available_at)
),
families AS MATERIALIZED (
    SELECT s.session_id, split_part(root.family, ':', 2)::bigint AS family_id
      FROM (SELECT DISTINCT session_id FROM given) s
     CROSS JOIN LATERAL decisions.learning_group(s.session_id) AS root(family)
     WHERE NOT EXISTS (
           SELECT 1 FROM decisions.learning_reserved_groups kept_back
            WHERE kept_back.group_key = root.family)
),
supplied AS MATERIALIZED (
    SELECT g.*, f.family_id, turn.id AS turn_id, turn.created_at AS turn_at, turn.user_prompt
      FROM given g
      JOIN families f ON f.session_id = g.session_id
      LEFT JOIN LATERAL (
           SELECT t.id, t.created_at, t.user_prompt
             FROM memory.operator_turns t
            WHERE t.session_id = g.session_id AND t.start_request_id <= g.request_id
            ORDER BY t.start_request_id DESC
            LIMIT 1) turn ON true
),
decided AS MATERIALIZED (
    SELECT s.item_id, s.decision_attempt AS attempt_id
      FROM supplied s
     WHERE s.decision_attempt IS NOT NULL
     UNION
    SELECT s.item_id, a.id
      FROM supplied s
      JOIN requests.requests own ON own.id = s.request_id
      JOIN requests.requests q
        ON q.operator_turn_id = s.turn_id AND q.session_id = s.session_id
       AND q.claude_code_agent_id IS NOT DISTINCT FROM own.claude_code_agent_id
      JOIN decisions.past_lesson_requests named ON named.request_id = q.id
      JOIN decisions.attempts a ON a.opportunity_id = named.opportunity_id
      JOIN decisions.items n
        ON n.opportunity_id = a.opportunity_id AND n.question_key = 'lesson_' || s.lesson_id
       AND n.left_out_by IS NULL
      JOIN decisions.effects f
        ON f.attempt_id = a.id AND f.item_id = n.id AND f.action = 'sent' AND f.failure IS NULL
     WHERE s.decision_attempt IS NULL AND NOT s.stayed_back
),
requested AS MATERIALIZED (
    SELECT d.item_id, min(said.state ->> 'task') AS words
      FROM decided d
      JOIN supplied s ON s.item_id = d.item_id
      JOIN decisions.attempts a ON a.id = d.attempt_id
      JOIN decisions.opportunities o ON o.id = a.opportunity_id
      LEFT JOIN decisions.records said ON said.id = a.record_id
      LEFT JOIN decisions.snapshots seen ON seen.opportunity_id = a.opportunity_id
     GROUP BY d.item_id
    HAVING count(*) = 1
       AND bool_and(coalesce(
               o.point = 'lesson_supply' AND o.session_id = s.session_id
               AND a.role = 'active' AND a.outcome = 'answered' AND a.asked_at <= s.supplied_at
               AND said.point = o.point AND said.session_id = s.session_id AND said.outcome = 'ok'
               AND said.text_withdrawn_at IS NULL AND seen.text_withdrawn_at IS NULL
               AND cardinality(seen.cut) = 0 AND cardinality(seen.missing) = 0
               AND said.state #>> ARRAY['lessons', s.lesson_id::text, 'text'] = left(s.item_text, 700)
               AND btrim(said.state ->> 'task') <> ''
               AND strpos(s.user_prompt, said.state ->> 'task') > 0
               AND NOT decisions.holds_left_out_text(o.id), false))
),
earlier AS MATERIALIZED (
    SELECT s.item_id, before.id AS turn_id, before.user_prompt
      FROM supplied s
     CROSS JOIN LATERAL (
           SELECT t.id, t.user_prompt
             FROM memory.operator_turns t
            WHERE t.session_id = s.session_id
              AND t.created_at < s.turn_at
              AND t.closed_at <= s.supplied_at
              AND (t.opened_by IS NULL OR t.opened_by = 'operator')
            ORDER BY t.created_at DESC
            LIMIT 1) before
),
answers AS MATERIALIZED (
    SELECT said.turn_id, right(said.answer, 4000) AS answer
      FROM memory.turn_answers(ARRAY(SELECT DISTINCT turn_id FROM earlier)) said
),
prompts AS MATERIALIZED (
    SELECT DISTINCT ON (v.operator_turn_id)
           v.operator_turn_id AS turn_id, v.session_id, v.embedding
      FROM memory.semantic_items v
     WHERE v.kind = 'turn_prompt'
       AND v.embedder_key = $2
       AND v.session_id IN (SELECT session_id FROM supplied)
     ORDER BY v.operator_turn_id, v.id
),
states AS MATERIALIZED (
    SELECT v.turn_id, v.embedding AS prompt,
           avg(v.embedding) OVER lately AS recent, array_agg(v.turn_id) OVER lately AS turns
      FROM prompts v
      JOIN memory.operator_turns t ON t.id = v.turn_id
    WINDOW lately AS (
           PARTITION BY v.session_id ORDER BY t.created_at, t.id
           ROWS BETWEEN 3 PRECEDING AND CURRENT ROW)
),
reworded AS MATERIALIZED (
    SELECT r.from_lesson_id AS lesson_id, min(coalesce(r.decided_at, r.created_at)) AS at
      FROM memory.lesson_relations r
      JOIN memory.lesson_relation_kinds k ON k.id = r.kind_id AND k.code = 'supersedes'
      JOIN memory.lesson_relation_statuses s ON s.id = r.status_id AND s.code = 'confirmed'
     WHERE r.decided_by = 'project_review'
     GROUP BY r.from_lesson_id
)
SELECT s.item_id, s.lesson_id, s.session_id, s.family_id, s.request_id, s.supplied_at, s.chance,
       s.place_score, s.match_score, s.kept_back_are_read, s.stayed_back,
       k.code AS kind, s.item_text AS lesson, coalesce(p.project_path, '') AS project,
       coalesce(reworded.at <= s.supplied_at, false) AS reworded,
       coalesce(sess.kind = 'fleet_seat'
                OR sess.launcher IN ('mike_fleet', 'temet_work', 'mike_job', 'other_program'),
                false) AS program,
       left(s.user_prompt, 8000) AS prompt, requested.words AS asked_request,
       left(earlier.user_prompt, 8000) AS earlier_ask,
       answers.answer AS earlier_answer,
       CASE WHEN near.can THEN 1 - (states.prompt <=> l.embedding) END AS prompt_match,
       CASE WHEN near.can THEN 1 - (states.recent <=> l.embedding) END AS recent_match,
       states.recent::real[] AS state,
       ARRAY(SELECT DISTINCT made.turn_id
               FROM unnest(states.turns || s.turn_id || earlier.turn_id) AS made(turn_id)
              WHERE made.turn_id IS NOT NULL
              ORDER BY made.turn_id) AS turns,
       decisions.learning_origin('lesson', s.lesson_id::text) AS lesson_row,
       seen.features -> ('lesson_' || s.lesson_id) AS recorded,
       coalesce(asked.served_model, asked.model_requested) AS asked_model,
       (asked.answers -> ('lesson_' || s.lesson_id) ->> 'noul')::float8 AS asked_chance
  FROM supplied s
  JOIN sessions.sessions sess ON sess.id = s.session_id
  JOIN memory.lessons l ON l.id = s.lesson_id
  JOIN memory.lesson_kinds k ON k.id = l.kind_id
  LEFT JOIN projects.projects p ON p.id = l.project_id
  LEFT JOIN reworded ON reworded.lesson_id = s.lesson_id
  LEFT JOIN requested ON requested.item_id = s.item_id
  LEFT JOIN earlier ON earlier.item_id = s.item_id
  LEFT JOIN answers ON answers.turn_id = earlier.turn_id
  LEFT JOIN states ON states.turn_id = s.turn_id
 CROSS JOIN LATERAL (
       SELECT states.turn_id IS NOT NULL AND l.embedding_model = $3 AND l.text = s.item_text AS can
       ) near
  LEFT JOIN decisions.attempts attempt ON attempt.id = s.decision_attempt
  LEFT JOIN decisions.records asked ON asked.id = attempt.record_id AND asked.outcome = 'ok'
  LEFT JOIN decisions.snapshots seen ON seen.opportunity_id = attempt.opportunity_id
