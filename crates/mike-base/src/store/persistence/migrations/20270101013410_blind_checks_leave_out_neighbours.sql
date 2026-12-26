-- #718: a decision about one turn also holds text of the turns around it. A blind check is not drawn, shown or
-- counted when any of those turns is left out, and not only the one the decision is about.
CREATE OR REPLACE FUNCTION decisions.item_is_left_out(of_item bigint)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1
          FROM decisions.items i
         WHERE i.id = of_item
           AND decisions.holds_left_out_text(i.opportunity_id))
$$;

COMMENT ON FUNCTION decisions.item_is_left_out(bigint) IS
    'Whether an exclusion covers any turn whose text the decision of this item may hold.';
