# Stalled agents

Read this when a subagent is reported silent, appears hung, or you must hand its unfinished work to another agent.

When an agent is reported silent for over 10 minutes, do not just keep waiting. Silence that long usually means a hung command or a dead agent.

1. Check for its running processes (for example `ps aux` filtered for the agent's commands or working directory).
2. If processes are running, it is working or waiting on a command; give it time or inspect what the command is.
3. If no processes run, the agent is dead. Stop it.
4. Its uncommitted edits are still in the working tree. Look at them (`git status`, `git diff`) and hand them to a fresh agent with a new brief that says what is done and what remains. Do not discard the work or redo it blindly.
5. Write the new brief with the safety rules from brief-rules, since a missing rule often caused the stall.

Lessons: 3867.
