-- #719: a decision about one turn also holds text of the turns around it: a short request is shown with
-- the request and the answer before it, and a late reply with the answer that came in between. When such a
-- neighbour was left out, its text stayed, because only the turn the decision is about was looked at.
--
--   decisions.turns_read_v           every turn whose text a decision may hold
--   decisions.holds_left_out_text()  whether one of them is left out now
--
-- A decision names its turns in decisions.snapshots.sources as {"kind": "turn", "id"}. One that names none
-- was made before that, or by a caller that does not say. Which turns it read is then not known, and any
-- left-out turn of its session counts.
SET LOCAL lock_timeout = '2s';

CREATE VIEW decisions.turns_read_v AS
WITH about AS NOT MATERIALIZED (
    SELECT o.id AS opportunity_id, o.session_id, o.operator_turn_id, o.request_id
      FROM decisions.opportunities o
    UNION ALL
    SELECT i.opportunity_id, i.session_id, i.operator_turn_id, i.request_id
      FROM decisions.items i
     WHERE coalesce(i.session_id, i.operator_turn_id, i.request_id) IS NOT NULL
), named AS (
    SELECT a.opportunity_id, a.session_id, a.operator_turn_id FROM about a
    UNION ALL
    SELECT a.opportunity_id, r.session_id, r.operator_turn_id
      FROM about a
      JOIN requests.requests r ON r.id = a.request_id
     WHERE r.operator_turn_id IS NOT NULL
    UNION ALL
    SELECT n.opportunity_id, NULL, s.id::bigint
      FROM decisions.snapshots n
     CROSS JOIN LATERAL jsonb_to_recordset(n.sources) AS s(kind text, id text)
     WHERE s.kind = 'turn' AND s.id ~ '^[0-9]{1,18}$'
    UNION ALL
    SELECT a.opportunity_id, x.session_id, x.operator_turn_id
      FROM about a
      JOIN decisions.snapshots n ON n.opportunity_id = a.opportunity_id
                                AND NOT n.sources @> '[{"kind": "turn"}]'
      LEFT JOIN memory.operator_turns t ON t.id = a.operator_turn_id
      JOIN eval.population_exclusions x ON x.session_id = coalesce(a.session_id, t.session_id)
                                       AND x.withdrawn_at IS NULL
                                       AND x.operator_turn_id IS NOT NULL
)
SELECT v.opportunity_id, coalesce(v.session_id, t.session_id) AS session_id, v.operator_turn_id
  FROM named v
  LEFT JOIN memory.operator_turns t ON t.id = v.operator_turn_id;

COMMENT ON VIEW decisions.turns_read_v IS
'Every session and turn whose text a decision may hold: what it is about, the turn of the message it is about, its items, and the turns named in decisions.snapshots.sources. A decision that names no turn there also has every left-out turn of its session, because nobody knows which it read. A turn can come more than once.';

CREATE FUNCTION decisions.holds_left_out_text(opportunity uuid)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
SELECT EXISTS (
    SELECT 1
      FROM decisions.turns_read_v v
     WHERE v.opportunity_id = $1
       AND eval.is_excluded(v.session_id, v.operator_turn_id))
$$;

COMMENT ON FUNCTION decisions.holds_left_out_text(uuid) IS
'Whether a decision holds text of a session or turn that eval.population_exclusions leaves out now. Ask before its text is shown, copied, replayed or learned from.';
