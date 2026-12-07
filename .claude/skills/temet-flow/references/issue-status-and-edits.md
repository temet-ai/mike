# Issue status and edits

Read this when you are writing a status update on filed issues or editing a GitHub issue body.

Status updates: lead with the actual work the operator wants done and what comes next for it. Put the list of edge-case issues after that, shorter. The operator asked where things stand and what is next, so a list of edge cases buried in the front hides the answer. Cover every issue that was filed, grouped under the work it belongs to.

Editing issue bodies: milestone planners edit each other's issue bodies at the same time. `gh issue edit --body-file` replaces the whole body, so a stale write silently erases another planner's change. Use this procedure:

1. Read the issue: `gh issue view <n> --json body,updatedAt`. Note `updatedAt`.
2. Prepare your new body from that version.
3. Just before writing, read `updatedAt` again with the same command.
4. If it is unchanged, write with `gh issue edit <n> --body-file <file>`.
5. If it changed, read the body again and apply your change to the new version. Then repeat from step 3.

When auditing, flag any body write that has no `updatedAt` re-check right before it. Appending a comment doesn't replace the body, so it is a safe alternative when you don't need to change the body.

Lessons: 3749, 3900.
