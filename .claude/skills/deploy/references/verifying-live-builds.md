# Verifying live builds

Read this when you are confirming which build is live or checking a change in live traffic on omit.

Which build is running: read `build.sha_short` from each machine's /api/health. To ask whether a commit is included, use `git merge-base --is-ancestor <your-commit> <running-sha>`.

Checking a mike change in live traffic on omit:
- Start counting from the mike.log line "recorded new build on the change log" for the new sha, or from the mike-stack-proxy restart in journalctl.
- Don't start from when /api/health first reports the new sha. On 5 Dec, /api/health showed 39c755248 about ten minutes before the change log recorded that build (09:59:51 SAST). Traffic in between behaved like the old build, so counting from health mixes old-build results into the new build's numbers.
- State which start marker you used when you report results.

After any deploy, confirm the live sha from /api/health on every machine you targeted before saying it shipped.

Lessons: 3875, 3876, 3880.
