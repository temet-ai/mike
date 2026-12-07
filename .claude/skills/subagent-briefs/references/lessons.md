Lessons behind the subagent-briefs skill for the `temet-proxy` project, each with its source turn.
<!-- mike-learning-generated:v1 -->

## [lesson:3866 rev:1] warning

When writing a subagent brief that runs commands, require: wrap anything that can wait in `timeout`; never run a command that reads stdin with nothing to read; write files with edit tools, not shell heredocs; keep screenshots in the scratchpad, never the repo; run checks in the foreground.

Source: lesson 3866; turn None; stage long_term; source harvester.

## [lesson:3867 rev:1] warning

When an agent is reported as silent for over 10 minutes, check for its running processes; if none run, stop it and hand its uncommitted edits to a fresh agent.

Source: lesson 3867; turn None; stage long_term; source harvester.
