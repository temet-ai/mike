SELECT EXISTS (
    SELECT 1 FROM wright.actions
     WHERE id = $1 AND fence = $2 AND state IN ('claimed', 'applied'))
