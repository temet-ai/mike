---
title: Run Wright in an isolated copy
status: active
created: 2026-12-26
updated: 2026-12-26
summary: How to run a second mike with Wright switched on that can reach nothing live, plant faults for it, and take one cause from finding to repair to later check in an afternoon.
---

# Run Wright in an isolated copy

Wright finds, investigates and repairs faults in mike itself, and it is off by default. This run
switches it on in a second mike that can reach nothing live. It was first done on 26 December 2026
for [#781](https://github.com/temet-ai/mike/issues/781) and
[#598](https://github.com/temet-ai/mike/issues/598); the figures are on those issues. It needs Linux,
`bwrap`, `socat` and the test database (`scripts/test-db/up.sh`), and uses about ten Claude sessions.

## The parts

- **A folder of its own** outside `/tmp` and Claude's scratch path as the sandbox sees it: mike does not
  treat a repository there as a project. Mounting it at another path, such as `/srv/drill`, is enough.
- **A database of its own** on the test server, with a role of its own and the extensions `vector`,
  `pg_trgm` and `pg_stat_statements`. In the config file: its ports, `database_url`,
  `spa_enabled = false`, `db_fallback_enabled = false`, `launch_backend = "none"`.
- **A clone whose `origin` is a bare folder** beside it. Start mike in the clone and set `MIKE_WRIGHT_REPO`.
- **Stand-ins first in `PATH`:** `gh` (answers from files, also for a pull request's checks, records each
  call, merges into the bare folder),
  `ssh` (refuses) and `mike` (answers `spawn open` for a follow-up fixer).
- **A sandbox with a network of its own.** Run `mike serve` inside `bwrap` with only `/usr`, `/etc`, the
  folder and the `claude` program mounted, `--clearenv`, and a new network namespace. Two `socat` pairs over
  Unix sockets lead out: to the test database and to `api.anthropic.com:443`, which a private `/etc/hosts`
  points at 127.0.0.1. Make the namespace with `unshare --user --map-root-user --net` and set
  `net.ipv4.ip_unprivileged_port_start` to 0 there: Wright's own sandbox does not start inside one that
  was given extra capabilities.
- **A copy of the Claude login without its refresh token.** A copy that has it can renew the login and sign
  the real sessions out.

Before switching anything on, run a probe inside the sandbox: ports 9987 to 9990, 5440, the local
network and GitHub must be closed, the home folder absent, and `gh`, `ssh` and `mike` the stand-ins.

## The run

1. Turn the other features off, disable the checks you do not need, set `fix_host` to the copy's machine name
   (`PATCH /api/wright/followup-limits`) and the build command (`mike project checks <folder> --build …`).
   Move the ids of `wright.followups` and `wright.repairs` far above the live ones: the real history of
   `main` names live ids in its commits, and Wright takes a commit that names an id as its fix.
2. Commit faults to the clone's `main` with ordinary messages, build with `MIKE_BUILD_IDENTITY=git
   scripts/cx build -p mike -p mike-mcp`, and run that build. A repair counts as deployed only when the
   running build contains its merge.
3. Switch `wright` on. Turn the checks on one after another, so that causes do not wait side by side and
   start comparison runs.
4. To let a day pass, subtract 24 hours from every time and day in the schema `wright`
   (not from `provider_threads`: the age of a conversation is real). The batch then closes and lands. Save
   the figures of block 3 of [wright-causes.sql](measurements/wright-causes.sql) first, because it compares
   Wright's times with those of requests.
5. Build and run the landed `main`, wait for the checks, and let another day pass for `healthy`.
6. Stop the copy, drop its database and role, remove the folder, and look at the live switch: it must
   still be off.

Wright holds back while the machine's load is above its processor count. On a busy machine give only the
copy a steady reading, and say so with the figures.
