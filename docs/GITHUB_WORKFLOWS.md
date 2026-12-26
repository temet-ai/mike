---
title: GitHub Actions Workflows
status: active
created: 2026-06-28
updated: 2026-12-22
summary: Reference for the GitHub Actions workflows in mike - which repository runs which, triggers, purpose, loop guards, and operational notes.
---

# GitHub Actions Workflows

Eleven workflows live in `.github/workflows/`. Actions is enabled on the
public repository `temet-ai/mike` and disabled on the private development repository
([`RELEASE_SOURCE_GATES.md`](RELEASE_SOURCE_GATES.md#hosted-ci-today)),
so nothing here runs privately: the workflows run only on the public repository.

Four are CI gates (pull requests, and pushes to `main` for three of them); one is an
advisory usability gate on frontend PRs; two are release workflows (a tag-triggered
alpha build and a manual candidate source-gate run); one builds each merge for our ARM64
machines; three are listed at the end
(`dependency-review.yml`, `docs-agent.yml`, `deps-agent.yml`).

---

## Workflows at a glance

| Workflow (display name) | Trigger | Purpose |
|---|---|---|
| `rust-quality.yml` ("Rust quality") | PR (Rust paths) + push to `main` (not docs or frontend only) + nightly + `workflow_dispatch` + `workflow_call` | Lint and every Rust test on every run |
| `storybook.yml` ("Frontend quality") | PR (frontend paths) + push to `main` (not Rust or docs only) + `workflow_dispatch` + `workflow_call` | Frontend advisory audit, typecheck, unit/integration/Storybook tests, Storybook build |
| `storybook-coverage.yml` ("Storybook coverage") | PR (component paths) | Enforces every new component ships a `.stories.svelte` |
| `e2e.yml` ("E2E") | Called by `release-alpha.yml` on a tag + `workflow_dispatch` + `workflow_call` | Playwright smoke tests |
| `ui-usability-review.yml` ("UI usability review") | PR (frontend UI paths) | Deterministic usability gate (svelte-check, layout-shift guard, grep self-checks) + advisory Claude-graded usability review |
| `release-alpha.yml` ("Release alpha") | Push of a tag `v*-alpha.*` + `workflow_dispatch` | Builds the archives with `scripts/release.sh`, and on a tag waits for the Rust gates and E2E, then publishes a pre-release and updates the Homebrew tap; see [`RELEASING.md`](RELEASING.md#the-tag-triggered-alpha-workflow) |
| `release-source-gates.yml` ("Candidate source gates") | `workflow_dispatch` only | Offline routing regressions plus the three reusable gates on the selected ref; see [`RELEASE_SOURCE_GATES.md`](RELEASE_SOURCE_GATES.md) |
| `arm-build.yml` ("ARM build") | Push to `main` | Builds the aarch64 binaries that `scripts/deploy-infra` installs on deus, infra and ha |

---

## `rust-quality.yml`

**Triggers:** pull requests touching the Rust, SQLx, toolchain or lint paths listed in the
file, pushes to `main` that touch more than docs and frontend, nightly, a release tag
through `release-alpha.yml`, `workflow_dispatch` and `workflow_call`.

**What runs when:**

| Where | What |
|---|---|
| Before a commit or a push | Nothing; there are no git hooks |
| Nightly, on the machine that turns it on | `scripts/nightly-tests` (systemd user timer `mike-dev-nightly-tests`, enabled where `.env` sets `MIKE_DEV_NIGHTLY_TESTS=1`): `scripts/lint-rust` and `make test-all`, every Rust tier, at `origin/main` in `.claude/worktrees/nightly` |
| Push to `main` | Rust `lint`, `tests` and `sqlx`; frontend `checks` |
| Pull request | Those plus frontend `storybook`; `sqlx` only when the pull request changes a migration, `.sqlx/`, `Cargo.lock`, the test database or a workflow |
| Nightly | Rust `lint`, `tests` and `sqlx` |
| Release tag | Rust `lint`, `tests` and `sqlx`, then E2E, before publishing |

`tests` is four jobs side by side: the library crates, the unit tests of `mike` and
`mike-mcp`, and those two crates' integration tests in two halves. Each compiles only what it tests, so
nothing is passed between jobs. All run against the test database of `scripts/test-db`, whose
image builds while the crates compile. `lint` also compiles the programs without their
test-only features, which no other job does.
`lint` also refuses two migrations with one number, on a pull request and on `main`
([what to do then](DEVELOPMENT.md#migration-numbers)).
A failure in one job does not stop the others. Setup shared by the jobs is in
`.github/actions/rust-setup`; only `main` saves its dependency cache, because pull requests'
copies filled the 10 GB the repository has and pushed `main`'s out.

**Concurrency:** `rust-quality-${{ github.workflow }}-${{ github.ref }}` with `cancel-in-progress` set for pull requests only. On a pull request only the latest push runs. On `main` a running job finishes and the newest push queues behind it, so a busy branch still gets a verdict (the caller's workflow name is in the group so a candidate run cannot cancel a main run).

**External actions used:** `actions/checkout`, `taiki-e/install-action` (nextest, cargo-deny), `Swatinem/rust-cache`. The toolchain is the one `rust-toolchain.toml` pins, installed by rustup.

---

## `storybook.yml`

**Display name:** "Frontend quality".

**Triggers:** PRs that touch `frontend/**`, `scripts/sb-test`, the frontend audit and
test-suite scripts, or the workflow file itself; every push to `main`; `workflow_dispatch`
and `workflow_call` (the last two unfiltered).

**What it does:** Installs pnpm dependencies, runs the frontend dependency advisory audit
(`scripts/test-suite frontend-audit`, [policy](RELEASE_SOURCE_GATES.md#frontend-advisory-policy)),
installs Playwright Chromium, rejects new visual-only unit tests that duplicate sibling
Storybook coverage, runs the authoritative `scripts/sb-test` gate (SvelteKit sync,
svelte-check, unit, integration, and Storybook browser tests), then runs
`pnpm run storybook:build` as the static-build smoke check.

**Concurrency:** `storybook-${{ github.workflow }}-${{ github.ref }}`, cancel-in-progress.

---

## `storybook-coverage.yml`

**Triggers:** PRs that touch `frontend/src/lib/components/**` or the workflow file.

**What it does:** Finds every newly-added `.svelte` file (not a story, not under `ui/`) in the diff and checks whether a sibling `.stories.svelte` exists. Fails with `::error` annotations for each missing story. This enforces the one-component-one-story rule at the CI layer.

**No concurrency group** — it's cheap and stateless.

---

## `e2e.yml`

**Triggers:** `workflow_dispatch` and `workflow_call` (from `release-alpha.yml` on a tag).

**What it does:** Installs pnpm + Playwright chromium (with OS deps) and runs `pnpm exec playwright test`.

**Concurrency:** `e2e-${{ github.workflow }}-${{ github.ref }}`, cancel-in-progress.

---

## `ui-usability-review.yml`

**Triggers:** PRs touching `frontend/src/**/*.svelte`, `*.ts`, `*.css`,
`scripts/usability-gate.sh`, or the workflow file itself.

**Two jobs:**
1. **`gate`** (always runs, blocking) — `scripts/usability-gate.sh` (deterministic grep
   self-checks for the binding rules: no truncation, no Tailwind `bg-[--foo]` miscompile), then
   `svelte-kit sync` + `svelte-check`, then the consolidated frontend
   architecture guards (`src/lib/frontendArchitecture.guard.test.ts`).
2. **`grade`** (advisory only, `continue-on-error: true`) — skipped on draft PRs and skipped
   entirely if no `ANTHROPIC_API_KEY` secret is set. When it runs, a headless Claude Code
   (`claude-sonnet-4-6`, read-only tools) diffs the PR against its merge-base, grades the changed
   frontend surface against the four usability skills as a rubric, and posts one sticky PR comment
   (marked `<!-- usability-grade -->`) with a verdict table and `file:line` findings. It never
   edits files or pushes.

**Concurrency:** `ui-usability-${{ github.ref }}`, cancel-in-progress.

The grep checks the `gate` job runs are written into `scripts/usability-gate.sh`, and the
`grade` job's four rubric dimensions are written into the workflow's prompt; neither reads a
skill file. The `grade` job is currently switched off in the workflow (`if: false`, with the
reason in a comment beside it).

---

## `release-alpha.yml` and `release-source-gates.yml`

`release-alpha.yml` ("Release alpha") runs when a tag matching `v*-alpha.*` is pushed, or on
manual dispatch (which builds and packages without publishing). Jobs: `validate`, then one
`build` per target (`ubuntu-22.04` for Linux x86_64, `ubuntu-22.04-arm` for Linux ARM64,
Apple Silicon on a macOS runner), then
`publish` on tags only. The steps, the Homebrew tap update, the secret it reads and the runs
so far are in [`RELEASING.md`](RELEASING.md#the-tag-triggered-alpha-workflow). The
Apple Silicon build runs on `macos-15`, the oldest Apple Silicon image GitHub still hosts.

`release-source-gates.yml` ("Candidate source gates") is `workflow_dispatch` only, with
`contents: read`. It runs the offline routing regressions, then calls `rust-quality.yml`,
`storybook.yml` and `e2e.yml` as reusable workflows on the selected ref. See
[`RELEASE_SOURCE_GATES.md`](RELEASE_SOURCE_GATES.md#hosted-routing-contract).

## `arm-build.yml`

Builds each merge for deus, infra and ha, so that deus, a Raspberry Pi, does not have to. What the
build is and how a deploy uses it is in
[`RELEASING.md`](RELEASING.md#githubs-arm64-build-for-a-deploy). It must cost nothing, and
`scripts/tests/test_arm_build_workflow.py` keeps it to these limits:

- It runs only on a push to `main`, one run at a time. A running build finishes, and only the
  newest push waits behind it, so the three machines are at most two builds behind.
- Both jobs use the standard `ubuntu-24.04-arm` runner, which is
  [free for public repositories](https://docs.github.com/en/actions/reference/runners/github-hosted-runners#standard-github-hosted-runners-for-public-repositories),
  and have a timeout. They are skipped if the repository becomes private.
- It keeps one artifact, `mike-arm-deploy`, for one day. After its own upload, a run deletes the
  ones before it. Artifact storage
  [counts towards the plan's allowance](https://docs.github.com/en/billing/concepts/product-billing/github-actions).
- It uses no cache and no secret.

It is not a required check.

---

`.github/dependabot.yml` turns routine npm and cargo version updates off and leaves security
updates on, one entry per folder so a fix in one folder never waits on a break in another.
Fixes within a major arrive as one PR per folder; a fix that needs a major arrives alone.
GitHub Actions versions update weekly as one group. Nothing merges automatically.

Code scanning is CodeQL default setup, configured in the repository's settings rather than a
workflow file. `dependency-review.yml` fails a pull request that adds a high or critical
advisory.

`docs-agent.yml` runs on a push to `main` and opens a pull request with documentation updates
([`development/docs-agent-pattern.md`](development/docs-agent-pattern.md)). `deps-agent.yml`
runs on Mondays at 06:31 UTC and opens a pull request that fixes dependency advisories and
deprecations.
