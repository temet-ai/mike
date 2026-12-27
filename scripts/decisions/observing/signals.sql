-- Why a decision may be worth a look. The answers themselves never leave this query: answer_group is a
-- hash that only says which decisions of one question got the same answer.
WITH given AS MATERIALIZED (
    SELECT DISTINCT (g.one #>> '{}')::bigint AS id FROM jsonb_array_elements($(items)) g (one)
), items AS MATERIALIZED (
    SELECT i.id, i.opportunity_id, i.question_key, i.axis, i.item_key, o.point,
           CASE i.target_type WHEN 'yes_no' THEN '["true", "false"]'::jsonb ELSE i.options END AS offered
      FROM given g
      JOIN decisions.items i ON i.id = g.id
      JOIN decisions.opportunities o ON o.id = i.opportunity_id
), same AS MATERIALIZED (
    SELECT i.id, min(j.id) AS same_as,
           bool_or(EXISTS (SELECT 1 FROM decisions.blind_checks b WHERE b.item_id = j.id)) AS is_blind_check
      FROM items i
      JOIN decisions.items j ON j.item_key = i.item_key AND j.axis = i.axis
      JOIN decisions.opportunities o ON o.id = j.opportunity_id AND o.point = i.point
     GROUP BY i.id
), calls AS MATERIALIZED (
    SELECT i.id, i.question_key, i.offered, a.id AS attempt_id, a.role, a.origin, a.outcome, a.asked_at,
           coalesce(a.record_id, a.reused_record_id) AS record_id
      FROM items i JOIN decisions.attempts a ON a.opportunity_id = i.opportunity_id
), given_answers AS MATERIALIZED (
    SELECT c.id, c.offered, c.attempt_id, c.role, c.asked_at, x.method, x.decides, x.answer, x.shares
      FROM calls c
      JOIN decisions.attempt_answers x ON x.attempt_id = c.attempt_id AND x.item_id = c.id AND x.answer IS NOT NULL
), second AS (
    SELECT c.id, c.offered, coalesce(o.evidence -> 'answers' ->> c.question_key, o.evidence ->> c.question_key) AS answer
      FROM calls c
      JOIN decisions.outcomes o ON o.record_id = c.record_id AND o.label_source IN ('second_answer', 'sonnet_rejudge')
), predictions AS (
    SELECT id, count(DISTINCT answer) AS different
      FROM (SELECT id, offered, answer FROM given_answers UNION ALL SELECT id, offered, answer FROM second) p
     WHERE offered ? answer
     GROUP BY id
), margins AS (
    SELECT a.id, min(top.first - top.next) AS margin
      FROM given_answers a
     CROSS JOIN LATERAL (
           SELECT max(s.share) AS first, (array_agg(s.share ORDER BY s.share DESC))[2] AS next
             FROM (SELECT (e.value #>> '{}')::double precision AS share
                     FROM jsonb_each(CASE WHEN jsonb_typeof(a.shares) = 'object' THEN a.shares ELSE '{}' END) e
                    WHERE jsonb_typeof(e.value) = 'number') s) top
     WHERE a.method <> 'rule' AND a.role = 'active'
     GROUP BY a.id
), chosen AS (
    SELECT DISTINCT ON (id) id, answer FROM given_answers
     WHERE decides AND role = 'active' ORDER BY id, asked_at DESC, attempt_id
), asked AS (
    SELECT c.id,
           bool_or(c.origin <> 'rule' AND c.outcome <> 'cancelled' AND (a.method IS NULL OR a.method <> 'rule')) AS asked_a_model,
           bool_or(c.origin <> 'rule' AND a.method IS NULL
                   AND c.outcome IN ('timeout', 'schema_error', 'partly_answered')) AS call_failed
      FROM calls c
      LEFT JOIN given_answers a ON a.attempt_id = c.attempt_id AND a.id = c.id
     WHERE c.role = 'active'
     GROUP BY c.id
)
SELECT to_jsonb(row) FROM (
    SELECT i.id AS item_id, s.same_as, s.is_blind_check,
           coalesce(q.asked_a_model, false) AS asked_a_model, coalesce(q.call_failed, false) AS call_failed,
           m.margin, coalesce(p.different > 1, false) AS answers_differ,
           left(md5(concat_ws('/', $(seed)::text, i.point, i.axis, c.answer)), 12) AS answer_group,
           c.id IS NOT NULL AS was_answered
      FROM items i
      JOIN same s ON s.id = i.id
      LEFT JOIN asked q ON q.id = i.id
      LEFT JOIN margins m ON m.id = i.id
      LEFT JOIN predictions p ON p.id = i.id
      LEFT JOIN chosen c ON c.id = i.id
     ORDER BY i.id) row;
