-- #629: OpenRouter credit per key scope, decided by the newest observation from any machine
-- (by checked_at). out_of_credit counts only while it is the newest and under 15 minutes old;
-- after that it reads unknown. A later answering from any machine on the scope clears it.
CREATE OR REPLACE VIEW state.openrouter_credit AS
SELECT DISTINCT ON (d.scope)
       d.scope,
       d.machine_uuid AS observed_by,
       d.condition AS observed,
       d.since,
       d.checked_at,
       CASE
           WHEN d.condition <> 'out_of_credit' THEN d.condition
           WHEN d.checked_at > now() - interval '15 minutes' THEN 'out_of_credit'
           ELSE 'unknown'
       END AS condition
  FROM state.dependencies d
 WHERE d.dependency = 'openrouter_credit'
 ORDER BY d.scope, d.checked_at DESC, d.machine_uuid;
