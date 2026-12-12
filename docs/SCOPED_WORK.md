---
title: Scoped work and actor continuity
status: draft
created: 2026-12-12
updated: 2026-12-12
summary: Ownership, durable progress, admission and the extension contract for session, project and machine work.
---

# Scoped work and actor continuity

Mike keeps work about a subject with that subject. An executor advances its durable input cursor,
records the result and leaves unrelated subjects free to proceed. The migration and acceptance map
is [#771](https://github.com/temet-ai/mike/issues/771), in milestone 15. This document distinguishes
the first connected implementation from the remaining actor and scope migrations.

## Ownership

| Owner | Owned facts and work | References |
|---|---|---|
| Session | Canonical identity, provenance, lifecycle, intent, contexts and actor progress | Project, location, machine and policy versions |
| Project | Goals, conventions, check commands, knowledge and aggregate learning | Locations and relevant sessions |
| Location | A checkout on one machine, branch, instruction sources and source cursors | Project and machine |
| Machine | Stable host identity, capabilities, resources and local observations | Locations, installation policy and assigned work |
| Mike installation | Shared settings, provider admission and installation-wide analysis | Machines, projects and aggregate results |
| Boot | One process lifetime, loaded build/settings and liveness | Stable machine identity |

A subject survives executor replacement. A project can have different source revisions in different
locations. Parents remain authoritative; a session reads their facts by reference. An unresolved
placement stays unresolved. A merge or retirement must redirect, settle or cancel affected work.

A human work thread can span sessions. An actor thread is the continuing assessment of one subject
by one configured actor for one purpose. Neither identity is a provider conversation ID.

## First connected queue: session roster

`mike-base::scoped_work` defines `SubjectRef`, `ActorId`, `WorkKey`, `Executor` and `WorkClaim`.
The first concrete subject variant is `Session`. `state.session_work` has a real session FK and a
unique key over session, actor kind, actor instance and purpose. Future project/location/machine
queues should preserve their own real FKs under the same execution contract. Adding a variant does
not migrate an actor by itself.

Roster input is a relevant closed turn. A trigger records pending work in the same transaction as
the source change. Notifications wake executors; the database retains the work after a missed
notification or process restart. Due selection applies session policy before the batch limit.
A bounded pool claims independent sessions, without allocating a task for every stored session.

Each claim names its machine, boot, input generation, expiry and fence. A completion checks its
fence and updates the roster result and processed generation together. Evidence arriving during
an older run remains pending. Failed and uncertain runs carry a reason and retry time. Existing
operator-owned goal fields remain protected. The old global roster-role selection is replaced;
a guard rejects unfenced side-call goal writes from an older binary during rollout.

```mermaid
flowchart LR
  Source[Committed subject evidence] --> Due[Durable due work]
  Due --> Claim[Bounded fenced claim]
  Claim --> Admission[Shared call admission]
  Admission --> Actor[Actor evaluation]
  Actor --> Commit[Result and processed generation]
  Commit --> Consumer[Roster or another named consumer]
  Source --> Wake[Wake hint]
  Wake --> Due
```

## Input validity and repeated work

A supply judgment uses one existing `verdict_deferred` memo per session/item. It records relevant
source revision, exact rendered input fingerprint, rubric, purpose, outcome and claim. An unsure
answer is a successful unresolved result. Unchanged inputs do not authorize another call merely
because a timer elapsed. New relevant evidence or a changed rubric allows reconsideration.

Transport and invalid-answer failures follow the bounded retry policy: 30 minutes, doubling up to
24 hours, with eight failures held through the live item's 14-day lookback. The historical failure
hold has no timer expiry; changing the rubric does not clear an exhausted item. A rate refusal waits
two hours without incrementing that failure count. Historical rubric migration uses
`supply_verdict_history`, with a separate five-item pass budget after up to 25 live items. Its
progress and backlog are exposed separately from the ordinary time-window figures.

Shared admission reserves a consumed call before dispatch. A short transaction enforces session
and provider call windows across executors; it never spans provider I/O. A crash leaves an uncertain
consumed attempt until its normal accounting window expires. A recorded receipt links the attempt
to `llm.calls` without double counting. This does not promise exactly-once external execution or an
exact dollar-spend ceiling when the final provider charge is unknown.

Atomic enforcement requires every call-producing process to use shared admission. During a mixed
rollout, legacy receipts count toward the windows, but an older process can still dispatch without
reserving capacity. Fleet build verification is part of the acceptance check.

The capture path uses cached facts and queues optional model assessments in bounded background
work. A missing cache entry is not permission to spend. The background classifier reads current
session facts before calling a model. Proxy lesson-floor and recall-topic assessments become
available to subsequent matching requests; direct API evaluation can await them. Recall-topic
assessments check context, model, rubric and source validity. Lesson-floor decisions retain their
existing session/context/lesson lifetime; they are not a general actor checkpoint.

## Projection and worker state

Projection followers read a durable generation before refreshing, and acknowledge it only after
successful application. Failures retain pending scopes with bounded retries. Independent
reconciliation deadlines recover missed notifications. Dirty scope sets are bounded and overflow
coalesces to a full refresh.

A worker's loop heartbeat, current lease, admission and useful result are different facts. An
expired lease cannot read as running merely because its old worker reports in. Repeated short idle
passes coalesce state writes while preserving counters, failures, meaningful results and awaited
schedule/window completions.

## Continuing actor threads

Roster supplies the first durable work path. The remaining session reasoning migration is
[#779](https://github.com/temet-ai/mike/issues/779), after the independent session scheduling work
in [#775](https://github.com/temet-ai/mike/issues/775).

An actor checkpoint should contain a version, processed cursor, accepted assessment, supporting
evidence references, settled decisions, unresolved questions and next expected evidence. It must
not persist private model scratchpads. New work receives the checkpoint and changed evidence
within an explicit context budget. Provider continuation is optional: expiry, compaction, model
changes and machine handoff must recover from the portable checkpoint. Never share one provider
conversation across unrelated subjects or configured actor instances.

Project review continuity remains in #780; machine recovery and Wright continuity
migrate in #781. They must connect a result consumer, replace the old substantive polling path and
preserve existing feature choices. #783 bounds placement-cache growth; #782 carries common progress
reporting. The tracker records their acceptance and deployment evidence.

## Project knowledge

`mike-base::location_work::Subject` distinguishes machine catalogs, location catalogs,
checkout facts and source collections. These use the shared executor identity and a
feature-owned claim in `mike-knowledge`. The machine and due time are indexed together.
Changes to location ownership, path or presence invalidate older claims. File events
coalesce by work ID. The collector verifies the boot, expiry, fence, specification
and source generation in the transaction that publishes documents, deletions, the
file inventory and the claimed input generation. Newer events stay due.

A failed source retries after 30 seconds, doubling up to 64 minutes. Each catalog
can publish built-ins while retaining previous declarations after a parse failure.
Checkout inspection updates origin, branch and the broader instruction inventory.
Only a vanished main checkout triggers a move lookup. If more than 64 candidates
would need inspection the worker leaves the location in place.

## Verification and rollout

Regression tests cover duplicate source updates, competing claims, a newer generation during a
run, stale completion, restart, withheld peers, failed refresh and shared final-call contention.
At constant active traffic, compare selection plans and memory with ten times the inactive history.
Measure useful results, duplicate/identical-input calls, oldest due age, refresh latency, provider
spend and state-write volume. Source tests are separate from fleet rollout and real-work evidence.
A merged change is not evidence that every machine is using it or that the consumer benefited.
