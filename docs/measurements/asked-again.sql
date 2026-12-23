\set ON_ERROR_STOP on
-- How often the operator has to say the same four things, per week, over the turns mike keeps:
--   machine    his machine is slow, or out of memory or disk, because of what sessions run
--   status     a bare question about where the work stands
--   go         a plain yes straight after a session's question
--   questions  turns, in sessions he typed in, that ended on asking whether to finish something
--              (commit, push, merge, deploy, install, restart, fix), which is what leads to a go
--   wording    text on a screen or in a reply sounds clever and says nothing, or is not plain
-- typed is all he typed that week, to set them against. Read-only, a few seconds:
--   docker exec -i armitage-pg psql -U mike_adhoc -d claude_proxy -X -v weeks=12 < docs/measurements/asked-again.sql
\if :{?weeks}
\else
\set weeks 12
\endif
BEGIN READ ONLY;
SET LOCAL statement_timeout = '60s';
SET LOCAL lock_timeout = '2s';

WITH turns AS (
    SELECT t.session_id, t.created_at, t.opened_by,
           btrim(regexp_replace(regexp_replace(regexp_replace(t.user_prompt,
               '^\s*The user sent a new message while you were working:\s*', ''),
               '\s*This is how Claude Code surfaces messages the user sends.*$', ''),
               '\[(Image|Earlier usage-limit notes)[^\]]*\]', '', 'g')) AS said,
           right(t.final_assistant_text, 420) AS ending
      FROM memory.operator_turns t
      JOIN sessions.sessions s ON s.id = t.session_id
     WHERE t.created_at >= date_trunc('week', now()) - make_interval(weeks => :weeks - 1)
       AND s.kind = 'interactive'
), told AS (
    SELECT *, lag(ending) OVER w AS before,
           lag(said) OVER w IS NOT DISTINCT FROM said AS repeated,
           bool_or(opened_by = 'operator') OVER (PARTITION BY session_id ORDER BY created_at) AS his
      FROM turns
    WINDOW w AS (PARTITION BY session_id ORDER BY created_at)
), marked AS (
    SELECT date_trunc('week', created_at)::date AS week,
           opened_by = 'operator' AND NOT repeated AND said <> '' AND left(said, 1) <> '<' AS typed,
           length(said) < 400 AND said ~* ('\m(lag(ging|gy|s)?|starved)\M|\mslow(ing|s)? (my|the|this|down)\M'
               || '|\m(my|the|this) (machine|pc|computer|mac)\M.*\m(slow|lag|kill|crash|resource|cpu|mem|disk|dying)'
               || '|\mkill(ing|s|ed)? (my|the|this|all ?m?y?) ?(machine|pc|resources|computer|mac)'
               || '|\m(so much|using|eating|chewing|taking|hogging).{0,25}\m(cpu|memory|ram|resources|disk|gb)\M'
               || '|out of (memory|disk|ram|space)|disk space|chrome (sessions|instances)|priorit.{0,25}build') AS machine,
           said ~* ('^(so|okay|ok|oi|and|right)?[ ,.]*(where are we( now| at)?|status|how far (are we|is (it|this))'
               || '|what.?s happening( now)?|what.?s the status.*|any (progress|news|updates?)|progress|update|and|well'
               || '|so|(so )?what ?now|now what|what.?s next)[ ?.!]*$') AS status,
           length(said) < 700 AND said ~* ('\mslop\M|clickbait|claude speak|\mwordy\M|ma(k|d)e it (too )?wordy'
               || '|(don.?t|do not|stop) (use|using|put|writ).{0,20} words?\M|wording'
               || '|what (does|do) (this|that|these|it|the) .{0,30}mean') AS wording,
           said ~* ('^((yes|okay|ok|please|then|so|just|well|sure|yeah),? )*((do|fix|get|implement) (it|that|this|them|all|both|so)'
               || '( all)?( done| in| fixed)?|go( for it| ahead)?|yes|yep|yeah|sure|proceed|okay|ok|approved)'
               || '( please| pls| now)?[ .!]*$')
               AND before ~* '\?|\mif you\M|\msay (go|the word|yes)\M|go-ahead' AS go,
           his AND ending ~* ('(want me to|shall i|should i|would you like me to|say (go|the word|yes)|your (go-ahead|word|yes)'
               || '|\mif you(.d)? (want|agree|like|prefer|say)\M)[^?!]{0,160}'
               || '\m(commit|push|merge|deploy|install|restart|fix|pull request|MR|PR)') AS question
      FROM told
)
SELECT week,
       count(*) FILTER (WHERE typed) AS typed,
       count(*) FILTER (WHERE typed AND machine) AS machine,
       count(*) FILTER (WHERE typed AND status) AS status,
       count(*) FILTER (WHERE typed AND go) AS go,
       count(*) FILTER (WHERE question) AS questions,
       count(*) FILTER (WHERE typed AND wording) AS wording
  FROM marked
 GROUP BY 1
 ORDER BY 1;
COMMIT;
