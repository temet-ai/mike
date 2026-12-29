---
title: Troubleshooting
status: active
created: 2026-06-17
updated: 2026-12-29
summary: Fixes for common local runtime failures — DB reachability, port conflicts, inspect-API Host/Origin 403s, MCP connection errors, and stale frontend state.
---

# Troubleshooting

Common local failures and their fixes.

## Runtime

### Capture DB unreachable (`connection refused`, DB-backed test / `start-proxy.sh` failures)

**Compiling needs no database connection, but raw `cargo` still needs the repo's env.** The sqlx
`query!`/`query_as!`/`query_scalar!` macros verify against the committed `.sqlx/` offline cache,
and there is no `DATABASE_URL` env var in this repo. What a bare `cargo build` in your shell
*does* lack is everything the untracked `.env` carries — `MIKE_DATABASE_URL`,
`MIKE_TEST_ADMIN_URL` and the rest — so any DB-backed test fails on an unset variable. Use
`scripts/cx <cargo args>` instead: it resolves the repo root from its own location (so it runs
from any cwd), sources `.env`, and builds through mbx into `target/mbx-1` (into
`target/` when mbx is not installed).

A live Postgres is required for two things: `scripts/sqlx-prepare` (to regenerate the `.sqlx` cache
after changing a query — needs `MIKE_DATABASE_URL`), and DB-backed tests (need
`MIKE_TEST_ADMIN_URL`, which clones an ephemeral per-test DB from a migrated template). Both
variables live in `.env`; neither is in `.cargo/config.toml`.

`start-proxy.sh` needs a reachable DB at runtime (persistence defaults ON), and it does **not**
start Postgres for you. Its preflight is not a plain exit-on-failure:

1. It TCP-probes the host and port parsed out of `MIKE_DATABASE_URL`. Reachable — it continues.
2. If that fails, it probes `MIKE_LOCAL_DATABASE_URL` as well, provided one is configured and
   `MIKE_DB_FALLBACK_ENABLED` is not `0`. If the local fallback answers, it prints that the
   proxy will fall back to it and continues — no prompt, no failure. See
   [local DB fallback](LOCAL_DB_FALLBACK.md).
3. With neither reachable, it asks on the terminal: `[r]` retry the probe after a pause, `[s]`
   start anyway (the build and smoke test run first, so the DB has until the smoke test to come
   back, and the deploy fails if it does not), or `[a]` abort. Enter means abort.
4. With no terminal to ask on — CI, a non-interactive agent — it takes the abort path and exits 1.

A development checkout on the same host as the stack reaches its database through `.env`. For an
installation-owned local PostgreSQL, run `mike db up` (Docker), or
`mike --config PRIVATE_CONFIG database provision`, or the thin
`scripts/local-db/up.sh --config PRIVATE_CONFIG` development wrapper. The Compose resource is
embedded and only `mike --config PRIVATE_CONFIG serve` runs migrations. See
[`INSTALLED_DATABASE.md`](INSTALLED_DATABASE.md). `docker-compose.dev.yml` in the repo root
still defines a `postgres` service under the `db` profile; there is no root
`docker-compose.yml`, so a bare `docker compose up -d postgres` fails with "no configuration
file provided" — pass `-f docker-compose.dev.yml --profile db`.

If queries fail with `connection refused` while Docker reports the container "healthy", check
host **disk space**: a full disk produces I/O errors that kill the DB port even though the
container looks up. The cargo build directory (`target/` in each checkout, or the directory
`CARGO_TARGET_DIR` names) is the usual culprit. `scripts/cx` reclaims space when free space is
low; to reclaim it by hand, clear old artifacts rather than running `cargo clean`, which forces
a cold rebuild.

### `No route to host (os error 65)` on the Mac after a deploy

On macOS the new build passes its smoke test, then fails under launchd with `No route to host` for
a database on the home network, and the deploy rolls back. The network is fine: `nc` reaches the
same address. macOS lets a launchd agent use the local network only for builds it has been told
about, and a deploy cannot tell it about a new one. Signing the binary with a fixed certificate
does not help, and neither does an app bundle (both tried on 17 December 2026). Programs inside a
terminal app count as that app, which is why the smoke test passes.

So the Mac's service runs mike in a herdr terminal named `mike`, through
[`scripts/launchd/in-terminal`](../scripts/launchd/in-terminal). launchd still starts it, restarts
it and stops it, and deploys work as before. To set it up on a Mac:

1. Install herdr core (`hc`) and allow **Herdr Core** under System Settings > Privacy & Security >
   Local Network.
2. Copy the script to `~/.config/mike/in-terminal`.
3. In `~/Library/LaunchAgents/ai.temet.mike.proxy.plist`, put its full path first in
   `ProgramArguments`, before the wrapper or the `mike` path that is there, and check that
   `ExitTimeOut` is `80` (a file from an older mike has none). Then run `launchctl bootout gui/$(id -u)/ai.temet.mike.proxy` and
   `launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/ai.temet.mike.proxy.plist`.

`hc ls` shows the terminal. mike's output still goes to `~/.local/state/mike/logs/proxy.log`.
`mike service install` writes the launch file without this, so check it after running that. A
database on the Mac itself, or reached over Tailscale, needs none of it.

### Database unreachable while mike runs

`GET /api/health` reports `persistence: {enabled: true, reachable: false}` and a top-level
`status: degraded`; DB-backed tests fail in bulk with `pool timed out while waiting for an open
connection`. A `degraded` payload whose only cause is the `llm` block is a separate condition;
read `persistence.reachable` to judge whether capture itself is healthy.

Check the database first (`mike doctor`, then `mike db status` for the Docker database, or
`docker logs` on its container for crash recovery, a checksum failure or a full disk). Start it
again with `mike db up`, which keeps the data. Do not restart `mike` and do not re-run any
migration: the connection pool reconnects and `persistence.reachable` returns to `true` within
seconds. A machine that cannot always reach its database can use
[local DB fallback](LOCAL_DB_FALLBACK.md).

### `Address already in use` on `:9988`, `:9989`, or `:9990`

`mike` itself opens three listeners: `:9988` the proxy bind, `:9989` the inspect bind, and
`:9990` the SPA bind. `spa_enabled` defaults **on**, and the SPA bind is not static-file-only —
it serves the whole `/api/*` router as well, so `:9990` answers inspect API calls too.

In development `:9990` is usually `vite dev` rather than mike: `scripts/start-proxy.sh` exports
`MIKE_SPA_ENABLED=0` precisely so the embedded SPA does not take the port the dev server wants.
That is why the same port means different things depending on how the stack was started.

The launcher auto-kills whatever holds those ports before binding. If it can't (permissions, a
different process holding the port on a locked-down machine), move the affected service:

| Service | Env | CLI flag |
|---|---|---|
| Proxy bind | `MIKE_LISTEN_ADDR` | `--proxy-listen-addr` |
| Inspect bind | `MIKE_INSPECT_ADDR` | `--inspect-listen-addr` |
| mike's embedded SPA bind | `MIKE_SPA_BIND` | `--spa-bind` |
| `vite dev` and the scripts | `MIKE_FRONTEND_PORT` | `--frontend-port` |

`MIKE_FRONTEND_PORT` does **not** move mike's own SPA listener — it is what the scripts and the
dev server read. Use `MIKE_SPA_BIND` for the embedded one, or `MIKE_SPA_ENABLED=0` to not bind
it at all.

Or free the port manually:

```bash
lsof -ti :9988 | xargs kill
```

### `the selected installation already has a daemon owner; use its private control connection`

`mike serve` takes a lock file, `daemon.lock` in the state folder (`~/.local/state/mike`), before it
binds any port, so two proxies cannot run for one installation. This message means another process
of the same installation holds that lock. When mike was set up with `mike service install`, that
process is the installed background service: launchd or systemd restarts it within seconds of
anything stopping it, and it takes the lock before a proxy you started yourself can. Run
`mike service status` to see its process id. `./scripts/deploy-proxy.sh` detects the service and
deploys through it (copy the binary, restart the proxy service), so only a proxy started by hand
with `mike serve` or an older copy of the script runs into this.

### `403` from the inspect API with `{"error":"host not allowed"}` or `{"error":"origin not allowed"}`

There is no authentication on the inspect API. The only thing guarding it is a Host/Origin
allow-list middleware (`crates/mike-base/src/web_base/host_guard.rs`), and this 403 is that middleware
rejecting the request before any handler runs. The response body is JSON and names which check
failed.

`host not allowed` means the request's `Host` authority is not one the guard accepts: the
listener's own address and `localhost`, `127.0.0.1` and `[::1]`, each at the listener's actual
port, plus anything in `MIKE_INSPECT_ALLOWED_HOSTS`. It fires when something reaches the API by
a LAN IP, a machine hostname, a container name or a reverse-proxy `Host`, or on the wrong port.
A request with no `Host` header is rejected too (`host required`) unless it is HTTP/2 or
HTTP/3 and carries a URI authority. Other messages name their own cause: `invalid host`,
`conflicting request authority`, `invalid origin`, and `cross-origin browser request requires an
approved origin` for an Origin-less browser request with cross-site Fetch Metadata.

`origin not allowed` means an `Origin` header was present and matched neither a configured SPA
origin nor the request's own `Host` authority (scheme, host and effective port all count).
`Origin: null` — a page opened from `file://`, a sandboxed iframe, some redirect chains — is
always rejected and cannot be allow-listed.

Fix by adding what is legitimately calling in:

- `MIKE_INSPECT_ALLOWED_HOSTS` (config `inspect_allowed_hosts`, default empty) — extra
  authorities the `Host` header may carry; a name without a port uses the listener's port.
- `MIKE_SPA_ORIGINS` (config `spa_origins`) — full origins allowed to make cross-origin browser
  calls. It does not add their hostnames as accepted `Host` values. When the list is empty the
  guard falls back to `http://127.0.0.1:9990` and `http://localhost:9990`.

The bind address of the listener is allow-listed automatically, unless it is a wildcard address.
[`LOCAL_ACCESS.md`](LOCAL_ACCESS.md) has the full rules.

**Allow-listing a host does not add authentication.** It widens who can reach an API that will
serve full captured request and response bodies to anyone who asks. Read
[`SECURITY.md`](SECURITY.md) before opening the bind beyond loopback — in particular *What the
Host/Origin guard does not do*.

### `ERR_MODULE_NOT_FOUND` from `vite dev`

A stale `.svelte-kit` cache. `cd frontend && rm -rf .svelte-kit && pnpm run dev`, then restart.

### MCP tools return connection errors

Check the proxy is up: `curl http://127.0.0.1:9989/api/health`. Confirm `MIKE_INSPECT_URL` in
`~/.claude.json` matches `MIKE_INSPECT_ADDR` (default `http://127.0.0.1:9989` on both sides).
A stale `mike-mcp` binary built before a tool-shape change can also surface as a
connection or schema-mismatch error rather than an obvious version mismatch.

### Claude Code request hangs

The proxy forwards rate-limit and `retry-after` headers verbatim — a hang usually means upstream
is rate-limiting. Check the request detail view; 429/529s show status and headers.

### Proxy memory keeps growing

Most of a large RSS can be freed memory that glibc keeps rather than data mike holds. Ask glibc
for its totals; they print to `.deploy/mike.log`:

```bash
sudo gdb -p "$(systemctl --user show -p MainPID --value mike-stack-proxy)" -batch -nx \
  -ex 'call (void)malloc_stats()' -ex detach
```

`system bytes` is what glibc took from the system, `in use bytes` what mike holds. With glibc's
default arena count (8 per core) the proxy held 926 MB for 159 MB in use after 8 hours, so the
`mike-stack-proxy` unit sets `MALLOC_ARENA_MAX=2` (194 MB for 98 MB). A proxy started any other
way does not get that setting. Check it with
`tr '\0' '\n' < /proc/<pid>/environ | grep MALLOC`. With `cap_manager.rss_ceiling_bytes` set,
memory that glibc keeps counts toward the ceiling and can make mike shed captures.

### Database latency looks better than the calls felt

`db_query_duration_ms{method, outcome}` records one sample per persistence call that started.
`outcome` is `ok` or `err` only when the call's result arrived. A wait abandoned before then
(its task cancelled, a timeout around it, a panic) records `dropped_before_completion`, timed
from the start to the drop. Read completed latency from `outcome=~"ok|err"` and abandoned waits
separately:

```promql
histogram_quantile(0.95, sum by (le, method) (rate(db_query_duration_ms_bucket{outcome=~"ok|err"}[5m])))
sum by (method) (rate(db_query_duration_ms_count{outcome="dropped_before_completion"}[5m]))
```

A `dropped_before_completion` sample says the caller stopped waiting, not what the database did:
the statement may still have committed. Do not read it as a rollback or as nothing written.

### Frontend shows stale data after a change

The SPA runs under `vite dev` with HMR, so most edits apply live. If a change doesn't show up (or
HMR gets stuck), reload the browser tab first — a full dev-server restart is rarely needed. If
reload doesn't help, HMR occasionally splits a context store across the old and new module
instance, leaving an in-memory guard wedged; a full reload (not just HMR) resolves that.

### The notice "mike's own decision model does not answer"

mike asks its own model at every decision point. After five failed calls in a row it pauses, tries again
after 30 to 60 seconds, and keeps this notice in `/api/health` until the model answers. Until then every
decision point does what it does without an answer. OpenRouter has no part in it.

1. Read the address in the setting `local_answers.url`, and check that this machine reaches it.
2. Check that `local_answers.model` is the name of the model that answers there. A server that runs
   another model counts as failed.
3. On the machine that runs the model, check its service. [How our own model is
   asked](DECISION_LABELS.md#how-our-own-model-is-asked) says how it is installed and how to go back to the
   former model.

The notice shows only for the machine whose mike cannot reach the model.

### The alert "Claude has refused the account on a machine"

Claude answered a background call with HTTP 401, 402 or 403, usually because the plan has ended or a
payment is past due. `claude auth status` still says the machine is signed in. The alert on the home
page and in `/api/health` names the machine, when the refusal began and what Claude said.

Run `claude auth login` on that machine, or pay or renew at <https://claude.ai/settings/billing>. mike
tries one small call every 30 minutes, and at once when it sees another account signed in (it looks at
least every 10 minutes), and the alert goes when Claude answers.

Until then the machine starts no other background Claude call. Its Claude worker roles go to a machine
whose account works, side calls use the next model in the chain, and a steering check with a Claude
model is stored as not judged with the code `claude_account_refused`. When every machine is refused, a
role that has only a Claude model has no holder, which the worker roles on the same page show.

To see the state: `/api/health` lists `provider:claude` as `account_refused` under `state.links`, and
the Machines page shows "Claude account" as not working. In `llm.calls` the checks have the actor
`claude_account_check`.

### An LLM worker stops running and nothing says so

Two rows in the capabilities list (shown on the home page and read from `/api/capabilities`) judge
the LLM workers by what they did, not by whether a key is set. `llm_role_health` reads the last
real outcome of each role from `llm.calls` over the last seven days: the steerers, turn judge,
session judge, lesson proposer and lesson relations. It reads `degraded` when the newest call
failed, `inert` when the last three or more calls all failed, and `degraded` when a role whose
switch is on has made no call for 48 hours (72 for the lesson proposer) or at all in seven days.
The fix line depends on the failure: HTTP 402 names the OpenRouter top-up page, 401 and 403 name
the credentials (on a `claude/` model all three name `claude auth login` and Claude's billing page), and a `transport_error` on a `codex/` model names `codex login status` (on a
`claude/` model, `claude auth status`; on an `agy/` model, `agy usage`). The row's detail starts with the active `llm.provider`.
When that provider is `claude`, `codex` or `agy` and its login is missing on the machine that runs the
proxy, the row reads `inert` with the login fix, and no other provider takes over.
`worker_toggles` reads `degraded` when the steerer, turn judge, session judge or `judge_lessons`
switch has been off for two days or more, and for `judge_lessons` it adds how many corrected
operator turns arrived since the switch went off. This is the situation of mike#608, where
`judge_lessons` stayed off for nine days after the OpenRouter account ran out of credit.

Calls made through the machine's Codex, Claude Code or Antigravity login (`codex/<model>`, `claude/<model>`, `agy/<model>`)
carry tokens but no price. The
spend API reports them as `subscription_call_count` on every group, caller and total, and the
usage page shows "Subscription" and "no per-call price" for a row where every call was one. The
weekly learning audit reports `worker_toggle_off` and `llm_role_failing` findings and the number
of days per month on which the lesson proposer made a call.

### Remote Control stops linking channels to sessions

mike depends on Claude Code's Remote Control protocol, which has no public spec and can change in
any client update. The proxy's health status carries a `remote_control_link` row (shown on the home
page and in `/settings`): of the Remote Control channels first seen in the last 24 hours, at least
15 minutes ago, how many were linked to a local session. It turns `degraded` when there are at
least five such channels and fewer than half are linked. That is what a protocol change looks like
in practice: on 2026-09-10 Claude Code 2.1.272 stopped sending the events mike linked channels
from, and no new channel was linked for six days (mike#268). On a normal day 85% to 99% link.

mike learns the link in two main ways. `mike spawn` records it when it starts a session. For every
other session, the channel-link sweep reads Claude Code's own session files,
`~/.claude/sessions/<pid>.json`, once a minute: each running session's file holds its local session
id and, under `bridgeSessionId`, its Remote Control id. If those files stop carrying
`bridgeSessionId`, sessions started by hand stop linking while spawned ones carry on, so a day with
only hand-started sessions shows the row as `degraded` although the protocol has not changed.

Two scripts check what moved: `scripts/rc-protocol-check-binary` reads the wire shapes mike's
Remote Control support depends on (endpoint paths, frame field names, status values) out of each
installed Claude Code binary, and `scripts/rc-protocol-check-capture` asks the same of the
traffic mike captured in the last hour, from the `remote_control.calls` and
`remote_control.call_payloads` tables.
