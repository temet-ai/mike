-- The audience pass asks about several lessons together. Each item belongs to the turn
-- that supplied its own lesson. The enclosing call can span projects.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE VIEW decisions.audience_source_turns AS
SELECT i.id AS item_id, t.session_id, t.id AS turn_id, r.id AS record_id
  FROM decisions.opportunities o
  JOIN decisions.items i ON i.opportunity_id = o.id
  JOIN decisions.snapshots p ON p.opportunity_id = o.id
  JOIN memory.lessons l ON l.id = substring(i.question_key FROM '^audience_([1-9][0-9]{0,17})$')::bigint
  JOIN memory.lesson_kinds k ON k.id = l.kind_id
  JOIN memory.operator_turns t ON t.id = l.source_turn_id AND t.session_id = l.session_id
                              AND t.project_id = l.project_id
  JOIN sessions.sessions s ON s.id = t.session_id AND s.project_id = t.project_id
  JOIN requests.requests first ON first.id = t.start_request_id AND first.session_id = t.session_id
                               AND first.operator_turn_id = t.id AND first.project_id = t.project_id
  JOIN requests.requests last ON last.id = t.end_request_id AND last.session_id = t.session_id
                              AND last.operator_turn_id = t.id AND last.project_id = t.project_id
  JOIN decisions.attempts a ON a.opportunity_id = o.id AND a.role = 'active'
  JOIN decisions.records r ON r.id = a.record_id AND r.point = o.point AND r.question_set = o.variant
 CROSS JOIN LATERAL (SELECT r.state -> 'lessons' -> l.id::text AS lesson,
                            r.questions -> i.question_key AS question) shown
 WHERE o.point = 'lesson_audience' AND o.variant = 'lesson_audience_v1'
   AND o.mode = 'on' AND o.origin = 'live' AND o.eligibility = 'eligible'
   AND o.session_id IS NULL AND o.operator_turn_id IS NULL AND o.request_id IS NULL
   AND (o.project_id IS NULL OR o.project_id = t.project_id)
   AND (r.project_id IS NULL OR r.project_id = t.project_id)
   AND i.session_id IS NULL AND i.operator_turn_id IS NULL AND i.request_id IS NULL
   AND i.left_out_by IS NULL AND i.target_type = 'choice' AND i.axis = 'audience_*'
   AND i.item_revision = l.revision::text AND i.item_key = 'lesson:' || l.id || '/rev:' || l.revision
   AND i.group_key = 'lesson_family:' || l.id
   AND i.options = '["any","operator"]'::jsonb
   AND l.archived_at IS NULL AND l.retired_at IS NULL AND (l.expires_at IS NULL OR l.expires_at > now())
   AND t.created_at <= t.closed_at AND t.closed_at <= l.created_at AND l.created_at <= o.first_asked_at
   AND first.claude_code_agent_id IS NULL AND last.claude_code_agent_id IS NULL
   AND decisions.learning_turn_stands(t.id)
   AND p.text_withdrawn_at IS NULL AND cardinality(p.cut) = 0 AND cardinality(p.missing) = 0
   AND p.feature_version = 'lesson_features_v1' AND jsonb_typeof(p.features -> i.question_key) = 'object'
   AND p.features -> i.question_key <> '{}'
   AND p.sources @> jsonb_build_array(jsonb_build_object(
           'kind','lesson','id',l.id::text,'revision',l.revision::text))
   AND NOT EXISTS (
       SELECT 1 FROM jsonb_array_elements(p.sources) src
        WHERE src ->> 'id' = l.id::text AND src ->> 'kind' = 'lesson'
          AND src ->> 'revision' IS DISTINCT FROM l.revision::text)
   AND a.origin = 'fresh' AND a.reused_record_id IS NULL AND a.asked_at >= o.first_asked_at
   AND r.created_at >= o.first_asked_at AND r.mode = 'on' AND r.text_withdrawn_at IS NULL
   AND r.session_id IS NULL AND r.operator_turn_id IS NULL AND r.request_id IS NULL
   AND shown.question ->> 'type' = 'choice'
   AND CASE WHEN jsonb_typeof(shown.question -> 'criteria') = 'object'
            THEN shown.question -> 'criteria' ?& ARRAY['any','operator']
             AND (shown.question -> 'criteria') - ARRAY['any','operator'] = '{}' END
   AND jsonb_typeof(shown.lesson -> 'text') = 'string'
   AND shown.lesson ->> 'text' = l.text AND l.text ~ '\S' AND shown.lesson ->> 'kind' = k.code
   AND jsonb_typeof(shown.lesson -> 'topic') IN ('string','null')
   AND (p.state IS NULL OR p.state -> 'lessons' -> l.id::text = shown.lesson)
   AND (p.questions IS NULL OR p.questions -> i.question_key = shown.question)
   AND NOT EXISTS (SELECT 1 FROM decisions.attempts other
                    WHERE other.opportunity_id = o.id AND other.role = 'active' AND other.id <> a.id)
   AND NOT EXISTS (SELECT 1 FROM decisions.attempt_requests ar WHERE ar.attempt_id = a.id)
   AND NOT EXISTS (SELECT 1 FROM decisions.blind_checks b WHERE b.item_id = i.id)
   AND NOT EXISTS (SELECT 1 FROM decisions.learning_reserved_groups g
                    WHERE g.group_key IN (i.group_key, decisions.learning_group(t.session_id)));

COMMENT ON VIEW decisions.audience_source_turns IS
    'The recording turn of a lesson in a batch audience decision. Only an item with the original wording, type, revision and lesson family can name that turn. The topic is the one in the recorded call.';

CREATE OR REPLACE VIEW decisions.session_observations AS
WITH notes AS MATERIALIZED (
    SELECT n.id, n.session_id, n.updated_at, n.data, decisions.session_note_digest(n.id) AS digest
      FROM workspace.session_notes n
     WHERE n.tags @> ARRAY['decision-evidence']
), stated AS MATERIALIZED (
    SELECT n.id AS note_id, n.session_id AS author_id, n.updated_at, n.digest,
           o.item_id, o.turn_id, o.basis, o.target
      FROM notes n
     CROSS JOIN LATERAL decisions.stated_observations(n.data) o
     WHERE n.digest IS NOT NULL
       AND o.item_id IS NOT NULL
       AND o.target <> 'unsure'
), earlier AS MATERIALIZED (
    SELECT e.source_key, e.origins
      FROM decisions.learning_examples e
     WHERE e.source = 'session_observation_v1'
       AND e.source_key = ANY (ARRAY(SELECT 'item:' || s.item_id FROM stated s))
), past AS MATERIALIZED (
    SELECT DISTINCT h.item_id, h.turn_id
      FROM decisions.past_lesson_holds h
     WHERE h.turn_id IS NOT NULL AND h.item_id = ANY (ARRAY(SELECT s.item_id FROM stated s))
), readable AS MATERIALIZED (
    SELECT DISTINCT l.point FROM decisions.learning_sources l
     WHERE l.source = 'session_observation_v1' AND l.role = 'fit'
), decided AS MATERIALIZED (
    SELECT i.id AS item_id, o.id AS opportunity_id, o.point, i.axis, o.first_asked_at, i.target_type, i.options,
           named.turn_id, asked.operator_turn_id AS request_turn_id, asked.session_id AS request_session_id,
           coalesce(i.session_id, own.session_id, o.session_id, turn.session_id, asked.session_id, audience.session_id) AS session_id
      FROM (SELECT DISTINCT item_id FROM stated) s
      JOIN decisions.items i ON i.id = s.item_id AND i.left_out_by IS NULL
      JOIN decisions.opportunities o ON o.id = i.opportunity_id AND o.eligibility = 'eligible' AND o.mode = 'on'
      LEFT JOIN decisions.audience_source_turns audience ON o.point = 'lesson_audience' AND audience.item_id = i.id
     CROSS JOIN LATERAL (SELECT coalesce(i.operator_turn_id, o.operator_turn_id, audience.turn_id) AS turn_id) named
      LEFT JOIN memory.operator_turns own ON own.id = i.operator_turn_id
      LEFT JOIN memory.operator_turns turn ON turn.id = named.turn_id
      LEFT JOIN requests.requests asked ON asked.id = coalesce(i.request_id, o.request_id)
     -- A decision filled in from its record counts only where its own words lead to its turn.
     WHERE (o.origin = 'live' OR i.id IN (SELECT p.item_id FROM past p))
       AND (o.point <> 'lesson_audience' OR audience.turn_id IS NOT NULL)
       AND EXISTS (SELECT 1 FROM decisions.attempts a WHERE a.opportunity_id = o.id AND a.role = 'active')
       AND o.point = ANY (ARRAY(SELECT point FROM readable))
), left_out AS MATERIALIZED (
    SELECT decisions.made_from_left_out(ARRAY(SELECT DISTINCT opportunity_id FROM decided)) AS opportunity_id
), linked AS MATERIALIZED (
    SELECT d.item_id, d.turn_id FROM decided d WHERE d.turn_id IS NOT NULL
    UNION
    SELECT d.item_id, d.request_turn_id FROM decided d WHERE d.request_turn_id IS NOT NULL
    UNION
    -- Where decisions.lesson_holds takes its turn from.
    SELECT d.item_id, r.operator_turn_id
      FROM decided d
      JOIN decisions.attempts a ON a.opportunity_id = d.opportunity_id AND a.role = 'active'
      JOIN decisions.attempt_requests q ON q.attempt_id = a.id
      JOIN requests.requests r ON r.id = q.request_id
     WHERE r.operator_turn_id IS NOT NULL
    UNION
    SELECT d.item_id, r.operator_turn_id
      FROM decided d
      JOIN decisions.effects e ON e.item_id = d.item_id AND e.status = 'delivered'
                              AND e.receipt ~ '^supplied_item:[0-9]{1,18}$'
      JOIN memory.supplied_items g ON g.id = CASE WHEN e.receipt ~ '^supplied_item:[0-9]{1,18}$'
                                                  THEN split_part(e.receipt, ':', 2)::bigint END
                                  AND g.decision_attempt = e.attempt_id
      JOIN requests.requests r ON r.id = g.request_id
     WHERE r.operator_turn_id IS NOT NULL
    UNION
    SELECT p.item_id, p.turn_id FROM past p
), linked_until AS MATERIALIZED (
    SELECT l.item_id, max(r.created_at) AS began_at
      FROM linked l
      JOIN memory.operator_turns t ON t.id = l.turn_id
      JOIN requests.requests r ON r.id = t.start_request_id
     GROUP BY l.item_id
), mismatched AS MATERIALIZED (
    SELECT d.item_id FROM decided d WHERE d.request_session_id <> d.session_id
    UNION
    SELECT l.item_id
      FROM linked l
      JOIN decided d ON d.item_id = l.item_id
      LEFT JOIN memory.operator_turns t ON t.id = l.turn_id AND t.session_id = d.session_id
     WHERE t.id IS NULL OR NOT decisions.learning_turn_stands(t.id)
), cited AS MATERIALIZED (
    SELECT t.id AS turn_id, t.session_id, t.closed_at, t.user_prompt, first.created_at AS began_at,
           least(t.closed_at, coalesce(last.completed_at, last.created_at)) AS worked_until
      FROM (SELECT DISTINCT turn_id FROM stated) s
      JOIN memory.operator_turns t ON t.id = s.turn_id AND t.closed_at IS NOT NULL
      JOIN requests.requests first ON first.id = t.start_request_id AND first.claude_code_agent_id IS NULL
      JOIN requests.requests last ON last.id = t.end_request_id
     WHERE decisions.learning_turn_stands(t.id)
), said AS MATERIALIZED (
    SELECT 'prompt' AS basis, c.turn_id, c.user_prompt AS words
      FROM cited c
     WHERE c.turn_id IN (SELECT s.turn_id FROM stated s WHERE s.basis = 'prompt')
       AND decisions.is_typed_by_the_operator(c.turn_id)
    UNION ALL
    SELECT 'closing', a.turn_id, a.answer
      FROM memory.turn_answers(ARRAY(
               SELECT c.turn_id FROM cited c
                WHERE c.turn_id IN (SELECT s.turn_id FROM stated s WHERE s.basis = 'closing'))) a
)
SELECT s.note_id, s.item_id, s.turn_id, s.basis, s.target,
       s.digest AS note_digest,
       decisions.learning_text_digest(w.words) AS citation_digest,
       s.updated_at AS available_at
  FROM stated s
  JOIN decided d ON d.item_id = s.item_id
  JOIN cited c ON c.turn_id = s.turn_id AND c.session_id = d.session_id
  JOIN said w ON w.turn_id = s.turn_id AND w.basis = s.basis AND w.words ~ '\S'
  JOIN sessions.sessions author ON author.id = s.author_id
  JOIN sessions.sessions subject ON subject.id = d.session_id
  LEFT JOIN linked_until u ON u.item_id = d.item_id
 WHERE s.updated_at >= c.closed_at
   AND s.updated_at >= d.first_asked_at
   AND CASE d.target_type
            WHEN 'yes_no' THEN s.target IN ('true', 'false')
            WHEN 'choice' THEN jsonb_typeof(d.options) = 'array' AND d.options ? s.target
            ELSE false END
   -- Sessions that belong to no known project all share one project row, which makes them strangers.
   AND (author.id = subject.id
        OR (author.project_id = subject.project_id AND author.project_id <> projects.sentinel_id()))
   AND NOT EXISTS (SELECT 1 FROM left_out x WHERE x.opportunity_id = d.opportunity_id)
   AND NOT EXISTS (SELECT 1 FROM mismatched x WHERE x.item_id = d.item_id)
   AND (d.point <> 'lesson_audience' OR c.turn_id = d.turn_id)
   -- A reaction requires the operator's unambiguous next message.
   AND CASE WHEN d.point = 'turn_judge' AND d.axis IN ('reaction', 'finds_fault')
       THEN s.basis = 'prompt'
            AND EXISTS (
                    SELECT 1
                      FROM memory.turn_facts f
                     WHERE f.operator_turn_id = d.turn_id AND f.next_genuine_turn_id = c.turn_id
                       AND NOT EXISTS (
                               SELECT 1 FROM memory.turn_facts also
                                WHERE also.session_id = f.session_id
                                  AND also.next_genuine_turn_id = f.next_genuine_turn_id
                                  AND also.operator_turn_id <> f.operator_turn_id))
       ELSE EXISTS (SELECT 1 FROM linked l WHERE l.item_id = d.item_id AND l.turn_id = c.turn_id)
        OR c.began_at > greatest(d.first_asked_at, u.began_at)
        -- Nothing names the turn. A turn stays open long after its last reply, and a decision about a prompt comes
        -- just before the first request of its turn, so the ask must fall while this turn was still working and
        -- no other turn may start up to five seconds after it.
        OR (u.item_id IS NULL
            AND d.first_asked_at BETWEEN c.began_at AND c.worked_until
            AND NOT EXISTS (
                    SELECT 1
                      FROM memory.operator_turns other
                      JOIN requests.requests r ON r.id = other.start_request_id
                     WHERE other.session_id = c.session_id AND other.id <> c.turn_id
                       AND r.created_at > c.began_at
                       AND r.created_at <= d.first_asked_at + interval '5 seconds'))
       END
   -- An edited turn invalidates this reading before comparing it with newer notes.
   AND NOT EXISTS (
       SELECT 1 FROM earlier old
        WHERE old.source_key = 'item:' || s.item_id
          AND old.origins @> jsonb_build_array(jsonb_build_object(
                 'kind', 'session_note', 'id', s.note_id::text, 'digest', s.digest))
          AND NOT old.origins @> jsonb_build_array(jsonb_build_object(
                 'kind', CASE s.basis WHEN 'prompt' THEN 'turn' ELSE 'turn_answer' END,
                 'id', c.turn_id::text, 'digest', decisions.learning_text_digest(w.words)))
   );

COMMENT ON VIEW decisions.session_observations IS
    'What sessions noted about decisions, as far as it holds up now. One row for each observation in a done decision_observations note whose decision was really asked and offered that answer (of the decisions filled in from old records, only those in decisions.past_lesson_holds), and whose cited turn is closed, still has the cited words and belongs to the decision: the turn it was about, or a later one of the same session. A lesson audience observation must cite the recording turn of that very lesson. The author works in the same project, and nothing involved is left out of learning. citation_digest is the digest of origin turn (basis prompt) or turn_answer (basis closing). Notes may contradict each other or stronger evidence: the collector settles that.';

-- Recheck the link before serving a fit, even if the next observation sweep has not run yet.
CREATE OR REPLACE FUNCTION decisions.audience_example_stands(of_example bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT EXISTS (
        SELECT 1 FROM decisions.learning_examples e
          JOIN decisions.audience_source_turns a
            ON a.item_id = substring(e.source_key FROM '^item:([1-9][0-9]{0,17})$')::bigint
           AND a.session_id = e.session_id
          JOIN decisions.items i ON i.id = a.item_id
          JOIN decisions.snapshots p ON p.opportunity_id = i.opportunity_id
         WHERE e.id = of_example AND i.item_key = e.item_key AND i.group_key = e.group_key
           AND p.features -> i.question_key = e.features
           AND (e.origins @> jsonb_build_array(jsonb_build_object('kind','turn','id',a.turn_id::text))
                OR e.origins @> jsonb_build_array(jsonb_build_object('kind','turn_answer','id',a.turn_id::text))))
$$;

CREATE OR REPLACE FUNCTION decisions.learning_example_stands(of_example bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM decisions.learning_examples e
         WHERE e.id = of_example
           AND CASE WHEN e.point = 'lesson_audience' AND e.source = 'session_observation_v1'
                    THEN decisions.audience_example_stands(e.id) ELSE true END
           AND (e.session_id IS NULL OR decisions.learning_session_stands(e.session_id))
           AND NOT EXISTS (
                 SELECT 1
                   FROM jsonb_to_recordset(e.origins) AS o (kind text, id text, digest text)
                  CROSS JOIN LATERAL (
                      SELECT decisions.learning_origin_now(o.kind, o.id) AS digest
                      OFFSET 0
                  ) now
                  WHERE now.digest IS NULL OR now.digest <> coalesce(o.digest, now.digest)))
$$;
