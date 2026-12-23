---
title: Why the Rust checks do not take over main's compiled crates
status: active
created: 2026-12-23
updated: 2026-12-23
summary: The Rust checks go on compiling mike's own crates from nothing on every push. Keeping main's compiled crates and the compiler's saved work in GitHub's cache was measured with mbx 2.5.1 and with plain cargo. It shortens lint and sqlx, but not reliably the test jobs, which a pull request waits for longest, and one set of entries fills most of the 10 GB. This records the measurements, a stale entry that passed a check it should have failed, and the recommendation.
---

# ADR 0006 — Why the Rust checks do not take over main's compiled crates

**Status: decided. Nothing is built.** GitHub keeps only the dependencies between runs, and every push
compiles mike's own crates again. The aim was every Rust job under 4 minutes, by also keeping main's
compiled crates and the compiler's saved work, so that a pull request compiles only what it changed.
That works, and small changes gain a lot, but on real merges the test jobs mostly stay above 4 minutes.

Two ways were tried. mbx is a compiler cache that restores compiled crates and the compiler's
incremental state, called saved work here. Plain cargo keeps only the dependencies and the saved work,
and compiles every crate of mike's again.

**Recommendation:** leave the tests as they are. For sqlx, plain cargo's saved work takes off 0.7 minutes
at the median (0.3 to 1.7, three merges). For lint, mbx takes off 2.4 minutes at the median. Plain cargo,
which cannot pass a stale entry in the way shown below, was not measured for lint and has to be before
that is built. Neither shortens the wait for a pull request's checks: a test job was the longest in all
20 runs.

## Minutes per job

GitHub's standard machines, 23 December 2026. "Today" is the median and range of 20 successful runs.
"With main's work" is worked out, not taken from a finished workflow: today's median job, less its median
compile step and 10 s for getting today's dependencies, plus the measured getting, unpacking and
compiling. For sqlx it is today's median less the difference between two runs on one machine, with and
without saved work. Only main would store an entry: 12 to 68 s more there, and for mbx another 4 to 56 s
to export it.

| Job | Today | With main's work | Merges measured |
|---|---|---|---|
| Library crates | 7.0 (5.6–8.6) | 5.2 and 7.2 | 2 |
| `mike` units | 6.2 (4.8–9.5) | 3.6 and 7.1 | 2 |
| `mike` integration 1/2 | 5.7 (4.5–8.3) | 5.8 (4.5–6.6) | 7 |
| `mike` integration 2/2 | 6.6 (4.7–8.9) | 6.1 (4.9–6.9) | 7 |
| Lint | 6.4 (4.4–7.5) | 4.0 (2.7–5.5) | 7 |
| sqlx | 4.4 (3.4–5.1) | 3.7 (2.7–4.1) | 3 |

The library job takes 3 minutes besides compiling. That leaves one minute for getting the entry and
compiling, and the quickest case measured took 93 s.

The compile step in seconds, getting and unpacking the entry added:

| Change | Library | Units | Integration | Lint | sqlx |
|---|---|---|---|---|---|
| As today: only the dependencies kept | 232 | 258 | 248 | 330 | 151–204 |
| From nothing, dependencies too | 366 | 299 | – | 335 | 304 |
| Nothing | 100 | 107 | 106 | 27 | – |
| One test in `crates/mike/tests` | 93 | 101 | 106 | 47 | – |
| One line in crate `mike` | 100 | 178 (see below) | 132 | 103 | – |
| One line in `mike-base` | 153 | 136 | 104 | 207 | 75 |
| #897 | 135 | 114 | 168 | 209 | 84 |
| #899 | 252 | 320 | 263 | 257 | 144 |
| #894 | – | – | 292 | 286 | 186 |
| #895 | – | – | 245 | 155 | – |
| #849 | – | – | 212 | 197 | – |
| #888 | – | – | 171 | 122 | – |
| #883 | – | – | 267 | 128 | – |

The numbered rows are real merges, taken back on top of `main` at `a013f17a`. sqlx and the `mike-base`
row of the three test columns are plain cargo, as are the library and sqlx figures from nothing; the
rest is mbx. With mbx the integration tests took 156 s for the `mike-base` line, so that row does not
compare with the one above it. The first row is the median compile step of the 20 runs, without getting
the dependencies; for sqlx it is the range of four runs. Every other figure is one run, and GitHub's
machines differ by up to half.

The library and units jobs were also timed on the other five merges, with an entry that lacked the unit
tests' saved work, so those are left out. Even so the library job came to 4.2 to 8.1 minutes and the
units job to 5.1 to 7.9. The 178 s for one line in crate `mike` has the same fault and was not repeated.

On one machine with 4 CPUs, the integration tests of #899 compiled in 263 s without saved work, 202 s
with mbx's and 194 s with plain cargo's. The units of #894 took 271 s with plain cargo's.

**Why real merges gain less.** Of the last 38 merges that touch `crates/`, 24 change `mike-base` and 11
more a crate between it and `mike`, so the crates above compile again. On the larger ones saved work takes
off about a quarter: on #899 every crate started from it, and `mike`'s unit tests still took 175 s.

## What goes in and out of the 10 GB

| Entry | mbx | Plain cargo | Kept today: dependencies |
|---|---|---|---|
| Tests | 5.2 GB for library and units, in two entries; 3.0 GB for one of all three without the unit tests' saved work | 3.4 GB | 0.6 GB |
| Lint | 1.8 GB | 2.3 GB | 0.4 GB |
| sqlx | not possible | 1.7 GB | 0.4 GB |

A full set with plain cargo is 7.4 GB in place of 1.5 GB, so one set fits and each merge pushes the last
one out. The databases of the CodeQL scan, put at about 120 MB per merge before this trial, come on top.
On the evening of 22 December main took 24 merges with Rust in six and a half hours. During the trial,
with 12.6 GB of its entries stored, a lint entry was gone 30 minutes after it was saved.

## A stale entry can pass a check

- **mbx passed wrongly.** The sqlx macros read `.sqlx/*.json` without telling the compiler, so mbx does
  not see those files change. With main's crates restored and one entry deleted that a query in
  `mike-base` needs, the build passed in 11 s. With `cargo::rerun-if-changed=../../.sqlx` in
  `crates/query_files.rs`, the same case failed in 8 s with "no cached data for this query".
  `crates/mike-setup` has query macros too and does not use that script.
- **Plain cargo failed, as it should,** with exit 101 and no guard. Main's outputs of mike's own crates
  are dropped before the entry is stored (`cargo clean --workspace`, with `target/debug/incremental` put
  aside), so every crate is compiled from the files that are there and every macro runs again.
- The sqlx job can never take over compiled crates: `cargo sqlx prepare --check` compares what the macros
  write while they are compiled.

mbx also stores no program linked with `-no-pie` (#859), which leaves out the library crates' unit
tests, and no saved work that holds a value the program does not, here `QUERY_FILES_DIGEST` in the unit
tests. The trial worked around both.

## How to carry on

Start with sqlx, and for lint measure plain cargo first. Leave today's dependency entries alone, and let
main store only `target/debug/incremental` beside them, compiled there from nothing; a job whose entry is
missing then runs as it does today. That is 1.2 to 1.5 GB for sqlx and about 1.9 GB for lint, worked out
from the entries above; storing them alone was not tried. Two such sets fit beside the dependencies, so at
the pace of 22 December, a merge every 16 minutes, an entry lives a little over half an hour. For the
tests, split the library job before trying a cache again.

The trial's workflow and scripts are in pull request #907, commit `aa724785`.
