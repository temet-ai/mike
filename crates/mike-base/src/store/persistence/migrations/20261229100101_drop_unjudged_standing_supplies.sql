-- #576: standing rows recorded before mike read the standing file block from the session's
-- requests were matched on project, routing date and embedding distance alone, so most name a
-- lesson the session never had. The ones with no verdict yet can never be confirmed and are
-- removed; judged rows stay as history.

DELETE FROM memory.supplied_items s
 WHERE s.route = 'standing'
   AND NOT EXISTS (
       SELECT 1 FROM memory.supplied_item_verdicts v WHERE v.supplied_item_id = s.id);
