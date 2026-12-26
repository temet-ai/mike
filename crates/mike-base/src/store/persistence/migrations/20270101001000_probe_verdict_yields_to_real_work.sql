CREATE OR REPLACE FUNCTION sessions.kind_rule_supersedes(p_new text, p_old text)
 RETURNS boolean
 LANGUAGE sql
 IMMUTABLE PARALLEL SAFE
AS $function$
SELECT COALESCE(
    p_old IS NULL
    OR sessions.kind_rule_rank(p_new) > sessions.kind_rule_rank(p_old)
    OR (p_old IN ('probe', 'jev_probe') AND p_new = 'probe_rejected'),
    false)
$function$;
