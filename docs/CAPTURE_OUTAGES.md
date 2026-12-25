---
title: Capture outages
status: active
created: 2026-11-05
updated: 2026-12-23
summary: What mike does when the database is down or the disk is full, how the person is told, which captures are lost, and how a stop that could not finish says so.
---

# Capture outages

Operator decision, 2026-11-05 (temet-ai/mike-private#63): when the database is down or the disk is full, mike
keeps forwarding so Claude keeps working, and tells the person there is a problem. Nothing
is refused.

## Behaviour

| Condition | Forwarding | Capture | The person is told |
|---|---|---|---|
| Database unreachable | continues, bytes unchanged | writes fail; blocks of streaming requests wait in the failed-block buffer (stage 7 of [CAPTURE_RETAINED_BYTES](CAPTURE_RETAINED_BYTES.md)) | desktop notice and an `mike::operator_notice` error log after two failed readings (about two minutes) |
| Database answers but writes stall (disk full, read-only volume) | continues | not written | the same notice, from `capture_stalled` in `/api/health` |
| Database back | continues | writes resume | one recovery notice |

The notice fires once per outage, however long it lasts, and once more when captures are
saved again. It is produced by the health refresher
(`crates/mike-features/src/api/handlers/health/capture_outage.rs`), which reads the same
reachability and `capture_stalled` signals `/api/health` reports, so the page and the
notice agree. A finished
request held in memory on purpose, up to 10 minutes for a subagent whose dispatch is not known
yet, does not count as a stall unless a capture write has failed since the last one saved.
Reachability is probed on the capture pool, the one capture writes use, and only
when the capture writer has not already answered: a tick that follows saved captures and no
failed ones reads healthy without a probe, so only an idle proxy, or one whose writes failed,
probes the database. A probe
that refuses counts as an outage reading; a probe that runs past its deadline logs a WARN
with each pool's size and the routes in flight, and five of them without a healthy reading
between raise the notice. A slow reading never announces recovery. Delivery is the desktop notification the worker-failure notice uses
(`omarchy-notification-send`, then `notify-send`); with neither installed the error log is
the notice.

## Loss window

- Detection takes up to two refresher ticks, 60 seconds each, plus the probe deadline.
  Requests in that window are captured only if the database is back before the buffers below
  drop them.
- A request forwarded during the outage is not recorded unless its failed blocks are still
  in the buffer when the database returns. The buffer is bounded by `max_store_bytes`
  (default 3 GiB); past it the oldest entries are evicted and counted as store evictions.
- A request evicted or lost at stop has no durable record. Mike does not mark it as
  complete; its `stream_blocks` rows are missing.
- Nothing already stored is affected.

## A request whose first write fails

The first write of a request (`insert_request_initial`, before it is forwarded) can fail
while the database still answers other statements. `capture_retry`
(`crates/mike-base/src/store/persistence/capture_retry/`) sorts the error:

- **Temporary** (pool, statement or lock timeout, lost connection, serialization conflict):
  the request is kept in memory and written, row, raw body, messages, tool calls and
  response together, when its answer completes, or as failed when it ends in an error. If
  that write also hits a temporary error it is tried again with a doubling delay from one
  second to one minute, for up to 30 minutes. The late request gets its `request_number` by
  send time, so it sits in its session's history in the order it was sent. The log names
  the timeout; it no longer calls the database down.
- **Refused** (a value Postgres rejects, class 22): the request row and raw body are still
  written; only the rows derived from the body are dropped, inside a savepoint. NUL
  characters no longer reach this path (see `docs/SCHEMA.md`, "NUL characters").
- **No answer** (a connection that is refused or lost, or none given within the pool's wait of
  five seconds): the first request to meet it waits those five seconds, and so do requests that
  are waiting with it. After that neither taking a request in, its queued mail and steerer notes,
  nor the first write of its finished answer asks the database: requests take the temporary path
  at once (`PersistHandle::unless_away`, `persistence/capture_reach.rs`). A background probe asks
  the capture pool again, at most five seconds after the one before it ended, and the first probe
  that is answered lets requests use it again. Retries and the writes at a stop always ask the
  database themselves. Still waiting for it on a request's way are a Codex request that names its
  thread or launch, and features that are off by default (workspace briefing, change record,
  recall, lessons).
- A request that could not be recorded at all (refused, or still failing after 30 minutes)
  is listed in `/api/health` under `unrecorded_captures.unrecorded` with its session, the
  time it was sent and the reason; `unrecorded_captures.waiting` lists requests that are
  kept and not written yet. Both are per process and start empty after a restart.

## Stopping

A stop closes the listeners, waits up to 10 seconds for connections, then up to 30 seconds
for background tasks (including capture writes) to finish.

- If the task wait runs out, mike logs `shutdown drain timed out after 30s with N background
  task(s) unfinished` at error level, does not log `shutdown complete`, and exits non-zero.
  Captures those tasks were still writing may be lost.
- Requests that wait for a retry are tried again as soon as the connections have ended or their 10
  seconds are over, and from then on one second after each failed try. Once the tasks have finished,
  mike waits up to 10 more seconds for them. If some are still not written, or a retry gave up in
  that time, mike logs them at error level with their session, the time they were sent and the
  reason, does not log `shutdown complete`, and exits non-zero. A service that restarts on failure
  then starts mike again.
- If shutdown as a whole passes 60 seconds, the hard deadline logs that and exits with
  status 1.
- A clean stop logs `shutdown complete` and exits 0. Only a clean stop means the captures
  that were in flight reached the database. Two things a clean stop does not cover: a
  first write that runs outside the tasks it waits for (such as that of a request whose client has
  just left, or whose session is just being placed), and one the database refuses, which is logged
  and does not change the exit.
