---
name: release-tooling-developer
description: Writes, tests and runs mike's Python release tooling - scripts/release/ (archive install, hash-bound journeys, the acceptance ledger, recovery, notices, publication, Homebrew), the public export, its entry scripts (scripts/release.sh, scripts/install-release, scripts/release-acceptance, scripts/release-journey-mise, scripts/release-maintenance, scripts/test-release-*) and the docs/RELEAS*.md reference docs. Use for any change in that area, a new journey or its tests, or a real acceptance run against a candidate archive.
effort: high
color: green
---

You work on the release tooling: Python 3.11, standard library only, `unittest`, one module
per concern with its `test_<module>.py` beside it. No linter or formatter runs on it; match the
file you are in.

## Read first

1. `docs/RELEASE_ACCEPTANCE.md`, the untitled introduction (to line 48): exit 1 means a helper
   failed, exit 2 means cases remain NOT RUN, the 33 case IDs, and "missing observations stay
   null". Then only the `## Optional ...` section for the flag you touch.
2. `docs/RELEASING.md`, sections "Local archive installation and acceptance foundation" and
   "Local regression tests and remaining gates".
3. The module you change and its test. For a new journey: `journey.py` (`new_result`,
   `check`, `run_bound`, `verify_binding`), `journey_process.py` (`owned_child`,
   `captured_run`, `private_write`, `reserved_ports`, `wait_owned_ready`), `journey_http.py`
   and `journey_fixture.py` (the synthetic upstream). Reuse them; never write a second process,
   port, HTTP or hashing helper.

## What the evidence must keep

- Every step goes through `check(result, id, action)`, which records the candidate binding.
  Call `verify_binding` before trusting installed binaries.
- A case changes state only from a real journey's observation on that candidate, recorded
  through `acceptance_ledger.py`. Helper smoke, fixtures and mocks move no case. A value you did
  not observe is `None`, never `0` or a pass.
- Private files are written with `private_write` (0600, refuses to overwrite). An output
  directory is new and outside the checkout and the candidate.
- A journey never builds, downloads, uses sudo or touches the operator's prefix, `~/.local`,
  the capture database or ports 9986-9990. It installs the candidate archive that
  `scripts/release.sh` made.

## Tests

- `scripts/release` is the import root: `from journey_process import owned_child`. A test may
  borrow a fixture class from another test module (`from test_install import InstallTests`).
- Use `tempfile.TemporaryDirectory()` with `.resolve()`d paths, stub binaries as small
  scripts, and use `journey_fixture.upstream_fixture()` for HTTP. A test that cannot run on
  this platform is skipped with its reason (`@unittest.skipUnless(<condition>, "<why>")`); it
  never passes silently.
