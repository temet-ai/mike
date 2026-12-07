---
name: subagent-briefs
description: "Write, review, or supervise briefs for subagents and background agents: what to put in the prompt when delegating work that runs shell commands, edits files, or saves screenshots, and what to do when a delegated agent goes quiet or stalls. Use when handing a task to a subagent, drafting or auditing a delegation prompt, checking whether a brief is safe, or when an agent seems stuck, silent, hung, or needs its unfinished edits taken over by a new agent. Not for doing a task yourself, such as taking, comparing or reviewing screenshots or running commands directly, when no subagent or brief is involved."
---
<!-- mike-learning-generated:v1 -->

# Subagent briefs

Subagent briefs decide whether a delegated agent finishes or hangs. An agent that runs a command waiting on stdin, or a long command with no time limit, goes silent and blocks the whole job. Files written through shell heredocs and screenshots saved in the repo leave a mess behind. A good brief states these rules up front, because the subagent cannot ask and will not guess them.

Steps for any task in this area:
1. Decide what the subagent must do and whether it will run commands, write files or capture images.
2. Write the brief with the safety rules from the brief-rules reference included explicitly, not assumed.
3. Run the agent and watch for silence. If it is reported silent for over 10 minutes, follow the stalled-agent reference.
4. When reviewing an existing brief, check it against each rule and name the rules it omits.

Reference files:
- [references/brief-rules.md](references/brief-rules.md): read when you are writing, reviewing or auditing a brief for a subagent that will run commands, write files or take screenshots.
- [references/stalled-agents.md](references/stalled-agents.md): read when a subagent is reported silent, appears hung, or you must hand its unfinished work to another agent.
- [references/lessons.md](references/lessons.md): read when you need the evidence and source turn behind a rule.
