# Share one checkout

Every session in a fleet edits the same folder, on the one branch the definition names. There is
no separate copy per session. That lets a worker see the others' finished work as soon as it is
committed. This page explains how the sessions share the folder, how commits are made, and how
mike checks the project without seeing anyone's unfinished edits.

![Three workers edit their own files in one folder; fleet_commit takes only a task's files into a private index and pushes; mike's watcher records every changed file; checks run in clean copies under .claude/worktrees](../images/fleet-shared-checkout.svg)

## Sharing the folder

- A worker changes only the files its task owns. The T1 worker edits `install.md` and nothing
  T2 or T3 owns.
- The folder's git index is shared, so a worker commits with `fleet_commit` rather than
  `git add` and `git commit`, which would take other sessions' files.
- To see what other sessions changed, a worker asks mike (`what_changed`) instead of reading
  `git status`, which would show everyone's unfinished edits mixed together.

## Committing with fleet_commit

A worker commits with the `fleet_commit` tool, or `mike fleet commit -m "<message>"` in its
pane. It:

1. takes every changed file its task owns, and names in a warning the changed files it leaves out,
   such as those another task owns;
2. builds the commit in a private index, so nothing else staged in the folder gets into it;
3. runs the repository's `.git/hooks/pre-commit` against that index, when the repository has one;
4. adds a `Fleet-Seat` line to the message naming the session that made the commit;
5. moves the branch only if nobody else committed in the meantime;
6. pushes, merging first if the remote has moved on.

It never refuses a commit on a judgement. A file outside the task, a check that fails on the
committed files, or a formatting problem comes back as a warning that the worker acts on.

When a push fails, for example because mike has no credentials for your remote, the commit
still lands on the branch, and every `fleet_commit` answer carries `push_error` with git's own
words until a push succeeds. If the remote holds commits the folder does not, mike merges
them in first, and stops if the merge would touch a file another session has not committed yet.

### Review a commit before it is pushed

When a commit needs a review first, the worker calls `fleet_commit` with `push: false`. The commit
lands on the branch and stays on your machine. After the review has passed, the worker calls
`fleet_commit` again with `push_commit` and the commit's sha, and mike pushes it.

A push sends every commit beneath it, so while one commit waits, later commits of the other
workers wait too. Their answers have `pushed` false and, in `push_held`, the commit they wait for
and the call that pushes it. If the worker has already ended, the coordinator can make that call.

### Verify what was committed and tested

Inspect the `fleet_commit` response's paths, `paths_from` and warnings, then compare
with the files your task actually changed. A changed file that belongs to no task, and whose
author mike could not tell, is left out and named in a warning; commit it by naming it. Read the resulting
commit without changing the shared checkout:

```sh
git show --stat --oneline <commit-sha>
git show <commit-sha>:<path>
```

If a file is missing, commit it with a second `fleet_commit` that names it; do not stage everyone
else's edits or treat the shared folder's successful build as proof that the commit compiles.

Use `Refs #<issue>` in fleet commit messages. Mike rewrites closing keywords such as
`Fixes` and `Closes` to `Refs`, leaving issue closure to the acceptance workflow. If a
brief asks for a conflicting keyword, follow the fleet rule rather than relying on
the brief to close the issue.

For a focused nextest run, inspect the reported test names and selected/executed count.
**Zero selected tests do not validate the change**, whatever the command's exit status.
Rust modules loaded with `#[path]` can have test paths different from their filenames;
verify the actual qualified name before selecting it, use the repository's supported
test wrapper, and report the command, commit or working-tree scope, count and result.
[Issue #424](https://github.com/temet-ai/mike/issues/424) reports mismatched brief
keywords and filters; this guidance does not claim the generator or runner was fixed.
Keep the check narrow rather than compensating with an unnecessary full suite.

## Who changed what

With `change_record` enabled, mike observes eligible file additions, changes and
deletions and records their time and likely author. It uses filesystem notifications
with periodic backstop scans, not a guaranteed once-a-second record of every file.
Ignored/build paths and, on newer builds, temporary session folders are excluded;
[watcher scope and version limits](../troubleshooting.md#newer-watcher-behavior) explain
the defaults and worktree-removal guard. If a record is absent, confirm the actual
checkout, Git status/diff and committed paths before concluding that no edit happened.
A change outside the session's own task is marked. If no task owns a change after
10 minutes, mike proposes a new task for it.

When an uncommitted edit breaks the project for everyone, mike works out which session's edit did
it and tells that session. If it is still broken 10 minutes later, the reference session is told
as well. The status screen shows how many minutes the folder has been broken.

## Checks run by mike

The definition names the project's check (`check.command`, for example `npm run build`). mike
runs it on every new commit, in a clean copy of that commit kept under `.claude/worktrees/` in
your repository:

| Copy | Used for |
|---|---|
| `mike-check`, `mike-check-2` | The project's check. Two can run at the same time. |
| `mike-gate` | The gate command, on every pushed commit. |

Each copy keeps its own build cache between runs. A worker's unfinished edits are never part of
the result, because the copy holds only the commit. mike does not copy untracked files such as
`node_modules` or `.env` into it, so the check command has to install what it needs itself.

A worker can ask mike for a result with `fleet_check`, which reuses a result already recorded
for the same commit or joins a run that is already going.

When a check fails, mike reads the file names in its output and tells the sessions that own
those files. That tells mike whom to contact, not who caused the failure.

A worker can also ask mike to run a narrower command in the shared folder itself, with its
unfinished edits (`fleet_check` with a command). That result is about the folder at that moment,
not about a commit, and it does not count as proof that a commit passes.

## Declared operations

Some commands are slow, or cannot run twice at once, such as two builds sharing one cache. A
project declares them in `.claude/fleet/operations.json`, and mike then runs each one only when
what it needs is free, and reuses a result when nothing it reads has changed:

```json
{
  "schema_version": 1,
  "execution": {
    "operations": {
      "build": {
        "command": "npm run build",
        "purpose": "the site builds",
        "resources": ["site-build-cache"],
        "inputs": ["src", "install.md", "quickstart.md", "package.json", "package-lock.json"],
        "cache_key": "node-22-v1"
      }
    }
  }
}
```

A project that declares nothing gets no limits: every command runs when it is asked for. Keep
`check.command` exactly equal to a declared command to give the check the same limits and
reuse.
