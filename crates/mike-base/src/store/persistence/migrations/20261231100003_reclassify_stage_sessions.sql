-- #604: sessions seen in the last 7 days whose cwd is a stage folder become kind 'stage', so a
-- resumed stage agent is classified as a new one would be. The folders match
-- session_state::kind::is_stage_cwd. Only a rule stage_cwd supersedes is replaced.
SET LOCAL lock_timeout = '2s';

UPDATE sessions.sessions
   SET kind = 'stage', kind_rule = 'stage_cwd'
 WHERE last_seen > now() - interval '7 days'
   AND (cwd ~ '/\.temet/worktrees(/|$)'
        OR cwd ~ '/temet-work[^/]*/state/(worktrees|readers)(/|$)'
        OR cwd ~ '/\.claude/worktrees/(readers|issue-[0-9]+)(/|$)')
   AND sessions.kind_rule_supersedes('stage_cwd', kind_rule);
