-- Files turns ($1) as a program's and removes what was concluded from them as if the operator had
-- typed them: interjections, asks, verdicts, open promises and directives, search rows and labels on
-- decisions. The decisions themselves stay: they say what the model answered.
WITH turns AS (
    UPDATE memory.operator_turns t
       SET opened_by = 'launcher', live_verdict_id = NULL, reaction = NULL, delivery = NULL,
           rationale = NULL, unmet_ask = NULL, evidence_quality = NULL,
           outcome_id = unknown.id, outcome_source = 'no_verdict'
      FROM (SELECT id FROM memory.turn_outcomes WHERE code = 'unknown') unknown
     WHERE t.id = ANY($1::bigint[]) AND t.opened_by = 'operator'
 RETURNING t.id, t.start_request_id
), facts AS (
    UPDATE memory.turn_facts f
       SET prompt_kind = 'launcher', prompt_rule = 'session'
      FROM turns WHERE f.operator_turn_id = turns.id
), classes AS (
    UPDATE prompt_kinds.classifications c
       SET kind_id = k.id, rule = 'session'
      FROM turns, prompt_kinds.kinds k
     WHERE c.request_id = turns.start_request_id AND k.code = 'launcher-prompt'
), said AS (
    DELETE FROM memory.interjections i USING turns
     WHERE i.request_id = turns.start_request_id
), asked AS (
    DELETE FROM memory.ask_ledger_entries a USING turns
     WHERE a.operator_turn_id = turns.id OR a.request_id = turns.start_request_id
), judged AS (
    DELETE FROM memory.turn_verdicts v USING turns WHERE v.operator_turn_id = turns.id
), promised AS (
    DELETE FROM memory.dossier_entries d USING turns WHERE d.operator_turn_id = turns.id
), found AS (
    DELETE FROM memory.semantic_items m USING turns WHERE m.operator_turn_id = turns.id
), chunks AS (
    DELETE FROM memory.operator_turn_chunks c USING turns WHERE c.turn_id = turns.id
), labels AS (
    DELETE FROM decisions.outcomes o USING decisions.records r, turns
     WHERE r.id = o.record_id
       AND (r.operator_turn_id = turns.id OR r.request_id = turns.start_request_id)
)
SELECT id AS "id!" FROM turns
