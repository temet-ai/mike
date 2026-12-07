Lessons behind the deploy skill for the `temet-proxy` project, each with its source turn.
<!-- mike-learning-generated:v1 -->

## [lesson:3063 rev:1] convention

When OPENROUTER_API_KEY changes in your shell secrets file, copy the new value into `~/.config/mike/openrouter.env` and restart mike.service.

Source: lesson 3063; turn None; stage long_term; source harvester.

## [lesson:3632 rev:1] warning

To replace a running deus ARM build with a newer commit, run scripts/deploy-infra and let deploy-arm-local build the newest wanted commit after the current one. `systemctl --user stop mike-arm-deploy` does not stop the build: prepare.py and cargo keep running and hold dist-out/.prepare.lock in the deploy-aarch64 worktree, so the next builds fail with "another preparation may be running". If it happens, kill that prepare.py process tree by pid, then remove .prepare.lock and the .prepare-* folder.

Source: lesson 3632; turn None; stage long_term; source harvester.

## [lesson:3875 rev:1] convention

Before restarting a deploy that was stopped (reaped for memory, killed, timed out), read each machine's running build from /api/health (`build.sha_short`) and check with `git merge-base --is-ancestor <your-commit> <running-sha>`: on temet-proxy other sessions deploy main often, and a second concurrent release build on omit is what pushes it out of memory.

Source: lesson 3875; turn None; stage long_term; source harvester.

## [lesson:3876 rev:1] warning

When checking a mike change in live traffic on omit, count from mike.log's "recorded new build on the change log" line for the new sha, or from the mike-stack-proxy restart in journalctl. Don't count from when /api/health first reports the new sha: on 5 Dec /api/health showed 39c755248 about ten minutes before the change log recorded that build (09:59:51 SAST), and traffic in between behaved like the old build.

Source: lesson 3876; turn None; stage long_term; source harvester.

## [lesson:3880 rev:1] correction

When Claude Code stops a background deploy for memory pressure and the brief says to ship, run the deploy again yourself in the foreground once memory recovers (Claude Code only stops background shells), then confirm the live build sha. Do not end the turn asking whether to deploy.

Source: lesson 3880; turn None; stage long_term; source harvester.
