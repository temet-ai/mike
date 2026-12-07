# Brief rules

Read this when you are writing, reviewing or auditing a brief for a subagent that will run commands, write files or take screenshots.

Put each rule below in the brief as an explicit instruction. A subagent starts with no memory of past failures, and each rule prevents a specific stall or mess.

1. Wrap anything that can wait in `timeout`, for example `timeout 120 <command>`. A command that never returns leaves the agent silent, and nobody can tell it from a crashed agent.
2. Never run a command that reads stdin when nothing is there to read. It blocks forever. Tell the agent to give such commands a file or explicit arguments, or to avoid them.
3. Write files with the edit/write tools, not shell heredocs. Heredocs can hang on quoting or stdin and mangle content.
4. Keep screenshots in the scratchpad directory, never in the repo. Otherwise they get committed or clutter the tree.
5. Run checks in the foreground. Background checks can be lost or leave processes running, and the agent then reports nothing useful.

When reviewing a brief, go through the five rules one by one and list any it omits or contradicts (for example a brief that says to run the dev server in the background, or to `cat > file <<EOF`). Propose the corrected wording.

Lessons: 3866.
