SELECT source_revision AS "source_revision!"
  FROM memory.supply_judgment_inputs
 WHERE supplied_item_id = $1
