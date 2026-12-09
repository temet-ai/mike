-- session_tool_errors reported "Bash: N finding(s) in N file(s)" (Wright finding 56, problem 91633):
-- slop-lint exits 1 and prints its findings, and the check only skipped Bash results that carried
-- nothing but "Exit code N". Any Bash result that starts with "Exit code N" is a command the session
-- ran that exited non-zero (a linter with findings, a Python traceback, a glob with no match): the
-- session's own work, not a mike tool fault. Such results are skipped with or without output. Bash
-- errors the harness produces without an exit code (permission and hook refusals, timeouts) and
-- every other tool still count.
UPDATE wright.checks
   SET query = replace(query,
                       $old$AND NOT (u.tool_name = 'Bash' AND t.body ~ '^Exit code [0-9]+\s*$')$old$,
                       $new$AND NOT (u.tool_name = 'Bash' AND t.body ~ '^Exit code [0-9]+(\s|$)')$new$),
       expects = replace(expects,
                         'a Bash result whose only error is a non-zero exit code is not counted',
                         'a Bash command that exits non-zero is the session''s own work and is not counted, with or without output'),
       updated_at = now()
 WHERE name = 'session_tool_errors'
   AND strpos(query, $old$AND NOT (u.tool_name = 'Bash' AND t.body ~ '^Exit code [0-9]+\s*$')$old$) > 0;
