---
name: deploy
description: "Deploy, release and restart work on temet-proxy and the mike service: shipping a commit to the machines, replacing a running ARM build, restarting a stopped or killed deploy, rotating the OpenRouter key, and checking which build is live. Use for reviewing or auditing a deploy, answering which sha is running where, or verifying a change in live traffic. Use it when asked to ship, release, push live, roll out, restart mike, or confirm a deploy landed, even without the word deploy."
---
<!-- mike-learning-generated:v1 -->

# Deploy

Deploying temet-proxy means getting a commit running on each machine (including omit and the deus ARM build) and proving it is live. Several sessions deploy main at the same time, and omit runs out of memory when two release builds overlap. So check what is running before you start anything, and confirm the live sha afterwards.

Steps for any deploy task:
1. Read each machine's running build from /api/health (`build.sha_short`) before acting.
2. To replace a running deus ARM build, use scripts/deploy-infra. Don't hand-stop mike-arm-deploy to cancel a build.
3. If a deploy is interrupted, don't just restart it. Follow the restart reference.
4. When the brief says to ship, finish the job. Run the deploy, then confirm the live sha, rather than ending the turn with a question.
5. For a live-traffic check, take the start time from the change log or the service restart, not from /api/health.

References:
- [references/running-and-restarting-deploys.md](references/running-and-restarting-deploys.md): read when you are shipping a commit, replacing a running ARM build, or restarting a deploy that was stopped, killed or timed out.
- [references/verifying-live-builds.md](references/verifying-live-builds.md): read when you are confirming which build is live or checking a change in live traffic on omit.
- [references/mike-secrets-and-restart.md](references/mike-secrets-and-restart.md): read when OPENROUTER_API_KEY changes or you must restart mike.service.
