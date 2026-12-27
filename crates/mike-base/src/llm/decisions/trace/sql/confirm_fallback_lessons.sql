-- A plain lesson goes out without an answer when the decider runs out of time. Such a supply named its
-- decision before the decision named the lesson: all it stored was one effect for the whole call, "none"
-- with a score of 0. This adds the effect of a lesson that did arrive, as the fallback it was and never as
-- an answer. The supply has to name the decision, the request of its prompt, and the lesson and revision
-- that were asked about. Any other effect, a draw or a second supply on that request leaves it alone.
INSERT INTO decisions.effects
       (attempt_id, item_id, opportunity_id, consumer, action, overridden_by, destination, status, receipt,
        decided_at, delivered_at, deliveries)
SELECT t.id, i.id, o.id, whole_call.consumer, 'sent', 'fallback', arrived.receipt, 'delivered',
       arrived.receipt, whole_call.decided_at, s.supplied_at, 1
  FROM memory.supplied_items s
 CROSS JOIN LATERAL (SELECT 'supplied_item:' || s.id AS receipt) arrived
  JOIN decisions.attempts t ON t.id = s.decision_attempt
  JOIN decisions.opportunities o ON o.id = t.opportunity_id AND o.session_id = s.session_id
  JOIN decisions.attempt_requests asked_for
    ON asked_for.attempt_id = t.id AND asked_for.request_id = s.request_id
  JOIN decisions.items i
    ON i.opportunity_id = o.id
   AND i.question_key = 'lesson_' || s.lesson_id
   AND i.item_key = o.subject_key || '/lesson:' || s.lesson_id
   AND i.item_revision = s.lesson_revision::text
  JOIN decisions.effects whole_call
    ON whole_call.attempt_id = t.id AND whole_call.item_id IS NULL
 WHERE s.supplied_at >= now() - interval '7 days'
   AND s.supplied_at >= t.asked_at
   AND s.decision_attempt IS NOT NULL
   AND s.decision_known
   AND s.item_kind = 'lesson'
   AND s.route = 'tether'
   AND s.chosen_by = 'text'
   AND s.given_at = 'prompt'
   AND s.chance = 1
   AND t.role = 'active'
   AND t.origin = 'fresh'
   AND t.outcome = 'timeout'
   AND o.point = 'lesson_supply'
   AND o.variant = 'lesson_supply_v5'
   AND o.mode = 'on'
   AND o.origin = 'live'
   AND o.eligibility = 'eligible'
   AND asked_for.how = 'prompt'
   AND i.left_out_by IS NULL
   AND whole_call.consumer = 'lesson_supply'
   AND whole_call.action = 'none'
   AND whole_call.status = 'no_action'
   AND whole_call.destination = ''
   AND whole_call.effective = '{"score": 0}'::jsonb
   AND whole_call.decided_at >= now() - interval '7 days'
   AND NOT EXISTS (
       SELECT 1 FROM decisions.effects other
        WHERE other.attempt_id = t.id AND other.id <> whole_call.id
          AND (other.item_id = i.id OR other.overridden_by IS DISTINCT FROM 'fallback'))
   AND NOT EXISTS (
       SELECT 1 FROM decisions.items situational
        WHERE situational.opportunity_id = o.id
          AND situational.question_key = 'situation_' || s.lesson_id)
   AND NOT EXISTS (
       SELECT 1 FROM decisions.lesson_draws d
        WHERE d.attempt_id = t.id AND d.lesson_id = s.lesson_id)
   AND NOT EXISTS (
       SELECT 1 FROM memory.supplied_items again
        WHERE again.decision_attempt = t.id AND again.request_id = s.request_id
          AND again.lesson_id = s.lesson_id AND again.id <> s.id)
 ORDER BY s.id
ON CONFLICT ON CONSTRAINT effects_one_per_destination DO NOTHING
