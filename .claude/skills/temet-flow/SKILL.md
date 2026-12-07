---
name: temet-flow
description: "Use for temet-flow work: wrapping up or closing Claude sessions (not GitHub issues), deciding which sessions are finished, checking on TemeT driver runs, giving status updates on filed GitHub issues and what's next, and editing GitHub issue bodies (gh issue edit --body-file) that milestone planners also edit. Also use to review or audit those actions, including auditing gh issue edit commands that were run or planned to see whether any were unsafe, and to answer questions about which sessions are safe to close or whether an issue body edit could overwrite someone else's change. Not for closing, labelling or marking a GitHub issue as a duplicate, which does not change its body."
---
<!-- mike-learning-generated:v1 -->

# Temet flow

This skill covers the housekeeping around temet-flow: closing finished sessions, reporting status on filed issues, and editing GitHub issue bodies that several agents touch. Mistakes here are costly. A closed session can't always be restarted, and an overwritten issue body loses another planner's work.

Steps for any task in this area:

1. Identify which sessions exist and which are actually finished. Don't assume that "done with" means every session. Check each one's state before you act on it.
2. Never close the temet-work session, and never close a session with an unfinished TemeT driver run. Finish the run or tell it to finish.
3. Before you write any issue body, re-read `updatedAt` and write only if it is unchanged.
4. When you report status, lead with the work the operator wants done. Put edge-case issues after it.

For reviews and audits, check the same rules against what was done or planned. Report any session closed that shouldn't have been, and any body edit (`gh issue edit --body-file`) made without an `updatedAt` re-check right before it.

- [references/session-wrap-up.md](references/session-wrap-up.md): read when you are asked to close sessions, clean up, or decide which sessions are finished.
- [references/issue-status-and-edits.md](references/issue-status-and-edits.md): read when you are writing a status update on filed issues, editing a GitHub issue body, or auditing issue body edits.
