# Running and restarting deploys

Read this when you are shipping a commit, replacing a running ARM build, or restarting a deploy that was stopped, killed or timed out.

Replacing a running deus ARM build with a newer commit:
- Run `scripts/deploy-infra` and let deploy-arm-local build the newest wanted commit after the current one.
- Do not use `systemctl --user stop mike-arm-deploy` to cancel a build. It does not stop the build: prepare.py and cargo keep running and hold `dist-out/.prepare.lock` in the deploy-aarch64 worktree. The next builds then fail with "another preparation may be running".
- If that happens, kill the prepare.py process tree by pid, then remove `.prepare.lock` and the `.prepare-*` folder.

Restarting a deploy that was stopped (reaped for memory, killed, timed out):
1. Read each machine's running build from /api/health (`build.sha_short`).
2. Run `git merge-base --is-ancestor <your-commit> <running-sha>`. If it succeeds, your commit is already contained in what is running and you may not need to deploy.
3. Why this matters: other sessions deploy main on temet-proxy often. A second concurrent release build on omit is what pushes it out of memory. Don't start one if someone else's deploy is covering your commit or still running.

When Claude Code stops a background deploy for memory pressure and the brief says to ship:
- Wait for memory to recover, then run the deploy again yourself in the foreground. Claude Code only stops background shells, so a foreground run isn't reaped.
- Confirm the live build sha afterwards (see the verification reference).
- Do not end the turn asking whether to deploy. The brief already answered that.

Lessons: 3632, 3875, 3880.
