-- The judge that answers the turn's other questions, Jev or Claude, beside the local model on one
-- question, was the turn corrected: one row per point, answerer and week of the decision, over the
-- turns both answered. Only the model of the newest answer counts, so that the rows are over the same
-- turns; the answers of earlier models stay in the table. `decided` counts the turns whose verdict took
-- this answerer's word on it. The truth is a reaction that Jev did not write: the operator's own, else
-- Claude's second answer. The turns Jev was unsure about have Claude's answer from the time of judging,
-- counted apart because it covers no other turns.
WITH newest AS (
    SELECT a.model
      FROM decisions.local_answers a
     WHERE a.error IS NULL
     ORDER BY a.answered_at DESC, a.id DESC
     LIMIT 1
),
answers AS (
    SELECT DISTINCT ON (a.record_id) a.record_id, a.model, a.yes, a.latency_ms
      FROM decisions.local_answers a
      JOIN newest n ON n.model = a.model
      JOIN decisions.records r ON r.id = a.record_id
     WHERE a.error IS NULL AND r.created_at >= $1
     ORDER BY a.record_id, a.answered_at DESC, a.id DESC
),
judged AS (
    SELECT r.id, r.point, date_trunc('week', r.created_at)::date AS week, r.latency_ms,
           r.composed -> 'verdict' ->> 'reaction' = 'corrected' AS yes,
           asked.answerer, COALESCE(r.composed -> 'live' ->> 'corrected_by', asked.answerer) AS decider
      FROM decisions.records r
      CROSS JOIN LATERAL (
           SELECT CASE WHEN r.model_requested LIKE '%typesafe/%' THEN 'jev' ELSE r.model_requested END AS answerer) asked
     WHERE r.id IN (SELECT record_id FROM answers)
       AND r.composed -> 'verdict' ->> 'reaction' IS NOT NULL
),
said AS (
    SELECT j.id AS record_id, j.point, j.week, j.answerer, j.yes, j.latency_ms, j.decider
      FROM judged j
    UNION ALL
    SELECT j.id, j.point, j.week, a.model, a.yes, a.latency_ms, j.decider
      FROM judged j
      JOIN answers a ON a.record_id = j.id
),
truth AS (
    SELECT DISTINCT ON (t.record_id, t.of_unsure) t.record_id, t.of_unsure,
           t.reaction = 'corrected' AS corrected
      FROM (SELECT o.record_id, o.id, o.labelled_at,
                   o.label_source = 'sonnet_rejudge' AS of_unsure,
                   o.label_source = 'operator_gold_axes' AS by_operator,
                   CASE o.label_source WHEN 'operator_gold_axes' THEN o.evidence ->> 'gold_reaction'
                                       ELSE o.evidence ->> 'reaction' END AS reaction
              FROM decisions.outcomes o
             WHERE o.record_id IN (SELECT id FROM judged)
               AND o.label_source IN ('operator_gold_axes', 'second_answer', 'sonnet_rejudge')) t
     WHERE t.reaction IS NOT NULL
     ORDER BY t.record_id, t.of_unsure, t.by_operator DESC, t.labelled_at DESC, t.id DESC
)
SELECT s.point AS "point!", s.answerer AS "answerer!", s.week AS "week!",
       count(*) AS "answered!",
       count(*) FILTER (WHERE s.decider = s.answerer) AS "decided!",
       percentile_cont(0.5) WITHIN GROUP (ORDER BY s.latency_ms) AS "latency_p50_ms?",
       count(c.record_id) AS "checked!",
       count(*) FILTER (WHERE c.corrected = s.yes) AS "checked_right!",
       count(u.record_id) AS "unsure!",
       count(*) FILTER (WHERE u.corrected = s.yes) AS "unsure_right!"
  FROM said s
  LEFT JOIN truth c ON c.record_id = s.record_id AND NOT c.of_unsure
  LEFT JOIN truth u ON u.record_id = s.record_id AND u.of_unsure
 GROUP BY s.point, s.answerer, s.week
 ORDER BY s.point, s.answerer, s.week
