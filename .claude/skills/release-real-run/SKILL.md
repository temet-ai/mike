---
name: release-real-run
description: What the release tools need on this host - the clean checkout, pinned Node and pnpm store the build refuses to start without, a disposable PostgreSQL 19 fixture, a real Claude session in a fresh HOME, and where evidence goes. Applies to scripts/release.sh, scripts/release-acceptance, scripts/release-journey-mise, scripts/release-maintenance and scripts/test-release-recovery-db, and to their refusals "source tree is not clean", "need preinstalled Node", ERR_PNPM_NO_OFFLINE_TARBALL, PERSISTENT_FIXTURE_INVALID_OR_UNAVAILABLE and "recovery fixture requires".
---

# Release tools on this host

This host has docker, mise, readelf and the toolchain.

## The candidate build

- `clean_source` refuses any untracked file, and a `git archive` copy fails because the tool reads a real Git checkout, so the shared checkout never passes preparation.
- The pinned Node is the exact version in `.nvmrc`; the host default is a different one. The frontend install is offline, so `pnpm fetch --frozen-lockfile` must have filled the store.
- Preparation forwards only `HOME`, `PATH`, `TMPDIR`, `CARGO_HOME`, `RUSTUP_HOME`, `CARGO_ZIGBUILD_ZIG_PATH` and `QEMU_LD_PREFIX` (`scripts/release/common.py`), forces `CARGO_BUILD_JOBS=1` and builds `--profile dist` (thin LTO) cold.
- The candidate directory is the path printed after `Candidate:`, under `dist-out/`.

## The PostgreSQL 19 fixture

`integration_recovery_fixture.py` accepts a cluster with password-free loopback TCP only, a port other than 5432 or 5440, PGDATA at the same absolute path for server and host, and PG19 clients. `mike-test-pg` fails all of that and the host's own `pg_dump` is older.

`.claude/skills/release-real-run/scripts/pg19-fixture.sh up <private-dir> <free-port>` (and `down <private-dir>`) provides one from `mike-test-pg`'s image; `MIKE_FIXTURE_IMAGE` names a different image.

## Journeys

- `scripts/release-acceptance` and `scripts/release-journey-mise` take `--candidate <dir>` and `--output <dir>`; other flags and their inputs are in the `## Optional ...` sections of `docs/RELEASE_ACCEPTANCE.md`.
- Exit 1 is a failed helper or step. `result.json` and `summary.txt` are private.
- Each journey brings its own HOME and ports; 9986-9990, 5440, 6667 and the capture database belong to the shared stack.

## A real Claude session

A fresh HOME is logged out (`claude auth status` shows `loggedIn: false`), and the journeys use a synthetic upstream. Real traffic needs `CLAUDE_CODE_OAUTH_TOKEN` in that process's environment, from `claude setup-token`, which needs the operator's browser.
