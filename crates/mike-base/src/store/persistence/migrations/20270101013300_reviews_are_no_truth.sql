-- #718: a label clicked on the review page is shown, and is not taken for the truth.
--
-- eval.labels calls a click there gold, and every reader ranked it above the labels that two models gave
-- separately. Nothing shows who clicked. The clicks stay in eval.labels, on the review page, and in place of
-- the judge's answer on the turn. Accuracy, rates, promotion gates and the corrections that mike searches
-- and groups read eval.counted_labels_as_of(), which leaves them out.
--
-- A label a session passes on counts only where the words it quotes are in a turn the operator typed.
SET LOCAL lock_timeout = '2s';

CREATE FUNCTION eval.is_unverified_review(method text, provenance jsonb)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT CASE
        WHEN $1 = 'operator_click' THEN true
        WHEN $1 IN ('operator_confirmed_relay', 'relayed_quote')
            THEN NOT decisions.is_typed_by_the_operator(
                CASE WHEN $2 ->> 'quote_turn_id' ~ '^[0-9]{1,18}$' THEN ($2 ->> 'quote_turn_id')::bigint END)
        ELSE false END
$$;

COMMENT ON FUNCTION eval.is_unverified_review(text, jsonb) IS
    'Whether nothing proves that the operator gave this label: it was clicked, or it was passed on with words that are in no turn he typed. Labels given by models are not reviews, so this is false for them; they are agreement among models, not the operator''s word either.';

CREATE FUNCTION eval.counted_labels_as_of(p_at timestamptz)
RETURNS SETOF eval.labels LANGUAGE sql STABLE AS $$
    SELECT l.* FROM eval.labels_as_of(p_at) l
     WHERE NOT eval.is_unverified_review(l.method, l.provenance)
$$;

COMMENT ON FUNCTION eval.counted_labels_as_of(timestamptz) IS
    'The labels that stood at that time and may be counted. Read this for accuracy, rates, gates and learning. eval.labels_as_of also has the unverified reviews and is for showing them.';
