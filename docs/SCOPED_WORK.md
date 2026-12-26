---
title: Scoped work and actor continuity
status: draft
created: 2026-12-12
updated: 2026-12-25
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
an older run remains pending. Failed and uncertain runs carry a reason and retry time. A call that a
limit refused is neither: `release_session_work` puts the session back to pending, takes back the
attempt the claim added and makes it due when the limit frees, so a refusal never counts towards the
eight attempts. The refusal can come from the shared hourly allowance, a provider limit, the spend
ceiling or the session's own daily cap. The row's reason then starts with `shared_refusal:`, or
`session_refusal:` for the daily cap. A model that was reached and failed still backs off from 30
minutes. While the shared allowance is used up the worker claims nothing, and otherwise it claims no
more sessions than there are calls left, so the longest wait goes first when a call is free. Each
change of a row to `failed` is kept in `state.session_work_failures`, because new evidence reopens
the row and clears its reason. Existing operator-owned goal fields remain protected. The old global roster-role selection is replaced;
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

## Session judges, steering and labels

A committed request feeds steering intake. A closed turn feeds the dossier builder. Changes to
eligible turn facts feed the turn judge even when the turn was already queued. The session judge
also wakes on changed digest evidence and session end. It rechecks the configured rubric, age,
attempt window, digest or settled end before calling a model. Historical runs keep their own
budget and ownership.

| Input | Work key within the session | Consumer and evidence |
|---|---|---|
| Completed request on a primary lane | `steering_intake / default / live` | The fleet reads the persisted prompt, response, diagnostics and tool calls. A quiet deadline belongs to the request that established it. |
| Prompt, response or quiet deadline | `fleet_steerer / steerer UUID / steering` | Evaluations reference the input. The first committed fire owns the request and trigger in `state.steering_output`. A step whose request has no operator turn waits for one until five minutes after the request completed, then ends as `no_turn` so the session's later steps run. |
| Committed intervention | `steering_delivery / default / live` | The injection queue or remote control receives the same UUID. Check the delivered request and acknowledgement separately from the attempt. |
| Closure or changed turn facts | `turn_judge / default / live` | The verdict and projection commit with the input receipt. Inspect the projected turn and its verdict ID. |
| Changed session evidence | `session_judge / default / live` | A verdict saves its follow-up in the same transaction. `judge_effect` repairs the overview, knowledge and affected turn projections without calling the judge. |
| Delivery, expiry or reversion | `reply_label / default / outcomes` | The reply labeller rechecks the settling rule for this intervention. |
| Correction verdict, or the session of an open one gets its first project | `lesson_proposer / default / corrections` | Evidence or the saved proposal is keyed by verdict. The existing proposal worker handles replay, promotion and cross-session analysis. While the session is on the `(no project)` sentinel the input ends `empty` and costs no call. |

`state.session_inputs` keeps each pending source separately. A repeated source changes its
revision. An older completion cannot acknowledge that revision. Completing one input returns the
other pending inputs to the queue. Within an ordered actor, the original request or turn's first
request determines evidence order. A retry changes readiness without changing that order. A late
predecessor also prevents an in-flight successor from committing. Labels and reconciliation of
already attempted deliveries can wait independently. A session cap pauses that session. A provider or role refusal
pauses its own resource. A refusal leaves the failure count unchanged. Each executor has two
slots. Calls time out before the five-minute claim expires.

### Work the judges leave out

The turn judge and the session judge act on sessions of kind `interactive`, `stage` and `unknown` that
were active in the last 24 hours. Other work is kept out of the open rows in two ways:

- `state.queue_session_input` writes nothing for these two actors when the session has another kind
  (`state.judged_kind`). A print session still gets its other work, such as its labels.
- Work that its claim leaves out later, because the session has been quiet for a day or got its kind
  after its work was queued, is settled: `status` becomes `waiting` and `last_result` says
  `session_quiet` or `session_kind`. Each machine does this at the start and every ten minutes
  (`session_jobs/left_out.rs`), also while the judge is switched off. A row whose input changed in the
  last minute is left for the next pass.

Settled work keeps its unfinished inputs, so here `waiting` does not mean that everything was judged.
The next input of the session makes the row pending again, and the judge takes the kept inputs first,
oldest first. An input that arrives while the session is still quiet, such as a late end, is settled
again by the next pass. When a session's kind changes from one the judges leave out to one they take,
the turns closed before the change are not queued, and its next turn is.

### Waiting without asking again

An input that has to wait keeps the model answers it already has, in `session_inputs.answers`. Its
next attempt, on any machine, takes them in the order they were given and asks only what was not
answered. An answer is found by a fingerprint of the role, the model and the exact request, so a
changed request is asked anew, and the three votes of a quorum stay three answers. A reused answer
makes no admission and no `llm.calls` row. A reused decision keeps its first record in
`decisions.records`. The answers are cleared when the input ends, and when it fails, because an
answer may be what failed. An attempt that dies with its process loses the answers of that attempt.
A prompt built inside an input must therefore not carry the time of the attempt.

`session_inputs.refused_by` names the resource and the limit of the last refusal, such as
`claude: rate_limit`, and `refusals` counts them. `session_resource_pause.cause` names the limit that
set the pause. The limits are `session_cap`, `rate_limit`, `call_ceiling`, `usage_limit`,
`spend_ceiling`, `out_of_credit`, `fallback_allowance`, `daily_allowance` and `unavailable`.

Steps without a turn are ended by a sweep, wherever they stand in their session. Each machine runs it
at most every 15 seconds before it claims steering steps, also while it may not run a steerer.
Quiet deadlines are left alone, and `force_fire` switches the sweep off.

### The proposer's daily allowance

The lesson proposer shares one number of calls a day. A correction takes its call in the transaction
that claims it, so no session has to start to find out that none is left. Claims wait for one row,
`allowance/lesson_proposer` in `state.session_resource_pause`, on all machines. The first claim that
finds no call left pauses the allowance until it can next open: midnight UTC, the start of the quiet
hours, or the idle time of the quiet hours, and never more than an hour, so a raised limit takes
effect within the hour. Until then no correction that needs a call is started. A correction below
the confidence limit needs none. It is recorded as evidence during the pause, also from behind one
that waits, which is why corrections may finish out of order. A call that the attempt did not spend,
for example because the provider was paused, is given back. `state.allowance_claims` keeps the time
of every claim and of every check that found the allowance used up.

Steerers run in configured order, live before shadow. The executor prepares the reminder, locks
the current input, resolves the evaluations and stores any intervention before broadcasting it.
Only the session's recorded machine can claim delivery. The sender locks that machine assignment
again when it records the attempt, before pushing or appending. If the process dies at this boundary,
the next sender looks for delivery evidence and leaves an uncertain attempt pending until it
settles or expires. This can leave an unsent reminder after a crash. Blind replay could send it twice.

The follow-up worker locks the claim before reading a saved judgment. It commits the overview,
knowledge, turn projections and completion receipt together. Only the latest accepted generation
can replace the summary. A user-written overview is preserved. The committed overview timestamp
wakes the embedding worker through `session_embedding_sources`. That worker refreshes the vector
when the session has a chunk mark.

For a trace, join `state.session_work.id` to `state.session_inputs.work_id`. Keep the input ID,
generation, fence, boot and machine. Join `state.session_calls` to `llm.call_admissions` by
admission ID and to `llm.calls` through the linked call ID. Count each admission once. Inspect
`result` before interpreting `result_id`. A submitted reminder, a persisted verdict, an applied
projection and an operator response are different observations. Record the running build and
feature state alongside a full day of latency, cost, duplicates and oldest due age.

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

An actor whose next step has to continue from its last conclusion saves that conclusion as a version in
`state.actor_checkpoints` ([#779](https://github.com/temet-ai/mike/issues/779)). Use the table for a new
actor of that kind: `body` is untyped, so each actor keeps its own shape there. Rows are only added. A
version is saved under the claim's fence, and only when the newest version is still the one it continues
from, so an expired claim cannot write over a newer conclusion.

The [project lesson review](#project-lesson-review) uses the table, with `project_work_id` naming the
project's work row. Rows with a `work_id` are saved assessments of single sessions, kept as history: no
code writes or reads them. Wright's causes have a record of their own (below).

## Machine recovery and Wright's causes

A change of a machine, model link, dependency, worker role or setting, or a failed request, runs the Wright
checks that depend on it ([#781](https://github.com/temet-ai/mike/issues/781)). Where a check can be narrowed,
the run is for the machine or role that changed and closes only its problems, so one machine's failure
leaves another's result alone. Checks that ask about every machine run whole. [ARCHITECTURE](ARCHITECTURE.md)
lists which change wakes which check. The machine a problem is about, the machine and boot that investigate
it and the launched session are separate facts.

A cause of Wright's problems is the subject of its investigations. Its record is the findings mike accepted,
with the questions, repairs and follow-ups that hang off them. It is read through the cause each problem
belongs to now, so a merge or a separation moves it without another step; `state.actor_checkpoints` is keyed
to the work row of a session or a project and cannot hold a cause. The next investigation is given that record and nothing of
another cause. Causes are compared in a run of their own after a finding is accepted.

A conversation is bound to its cause through the accepted
finding, to its purpose, its model and its machine. The next investigation forks a copy of it while it is
under 55 minutes old and at most 400,000 tokens, and starts from the record in every other case. What a run
wrote that was not accepted reaches neither the conversation nor the record.

An investigation, a reply and a known fix each have one result after another machine takes over. An
investigation is accepted only while its row is live. A reply job and a known fix carry a fence that goes up
with each claim. The figures come from [wright-causes.sql](measurements/wright-causes.sql).

Project review continuity remains in #780. It must connect a result consumer, replace the old substantive polling path and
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

When the checkout directory is missing and the location is already marked gone,
the catalog keeps its pending generation and stops scheduling retries. The checkout
observer still reconciles the location. A change to its presence, root or owner
makes the catalog due again. An incoming file hint can also wake it. For a catalog,
permission errors and missing directories at locations still marked present retain backoff.

A source whose own folder is missing records the failure once and stops scheduling
retries, whether or not its location is marked gone. File hints are kept but do not wake
it. A catalog that finds the folder, or a change to the location, makes it due again.
Other errors retain backoff.

## Project lesson consolidation

A recorded lesson starts raw. Consolidation gives it its embedding and moves it to daily, the first
stage that sessions are given. Each night the daily lessons move to long-term and a project over its
limit is trimmed. `state.project_work` has one row per project and purpose (`raw_to_daily`,
`daily_to_long_term`): the claim, when it is due, its failures in a row and its last result. Which
lessons wait is read from the lessons themselves, through the view `state.project_lessons_waiting`,
so a merged project's lessons take their work with them.

The worker `lesson_consolidation` runs on every machine with two slots. One statement claims the
projects that wait longest, for five minutes, so of two machines one gets a project and one that
hangs holds back no other. Lessons are embedded outside a transaction, 60 seconds each and four
minutes a pass. One transaction then locks the project and the claim, promotes each lesson whose
project, text revision and raw stage are still what was read, writes the run with its actions, and
releases the claim. A run that changed no lesson is not written.

| What went wrong | What happens |
|---|---|
| The embedder refuses a lesson (400, 413, 422) | The pass goes on. The lesson is in `refused` and is tried again after a minute, doubling to an hour. After eight attempts it is held until its text changes |
| The machine gets no connection to the embedder | The pass stops and saves what it has. The project is due again at once, for another machine, and neither it nor the lesson is marked. This machine records that it cannot reach the embedder, asks for an early probe and claims no raw lessons until a probe of its own passes |
| Any other embedding error, also no answer within 60 seconds, 401, 403 and 404 for a model that is not installed | The pass stops at that lesson and saves what it has. The project waits 30 seconds, doubling to ten minutes, for all machines together. The lesson is in `unanswered`, and the next pass asks it after the others |
| The database fails | `attempts` goes up and the project waits 30 seconds, doubling to an hour |
| The claim expired, the lesson was edited, or the project was merged | The result is dropped and the lesson stays raw |

The two cases differ because a machine without a connection says nothing about the embedder, while an
error the embedder gave would be the same for every machine. When no machine can connect, each one
fails once and stands back, and the work goes on with the first probe that passes, at most ten minutes
after the embedder is back. While another machine holds a project, the others look again every 30
seconds, so one that is handed back is taken within that time.

A merge is the only way a project is retired today. It locks the project first, closes its work and
then moves its lessons. It also holds the surviving project's row, so that project cannot be merged
away meanwhile. A consolidation takes its locks in the same order: project, work, lessons.

What concerns the whole installation is done by the machine that holds the role `lesson_upkeep`:
the relations between lessons, released shape holds, retirement and the removal of expired lessons.
Upkeep has one run for each nightly hour, kept apart by the unique `cutoff` of
`memory.consolidation_runs`. Its effects and the end of the run are one transaction under a lock. A
machine that takes the role over while a run is working, however long, changes nothing, and it
resumes the run of a machine that died.

The state of a project, `/api/projects/{project}/state`, lists its `work`: lessons waiting and since
when, due time, attempts, last error and result, the holder, and the refused and unanswered lessons.
The figures for a period come from [project-work.sql](measurements/project-work.sql), and
[project-work-window.sql](measurements/project-work-window.sql) gives the first full day on which
every machine ran a build with this worker:

```sh
docker exec -i armitage-pg psql -U mike_adhoc -d claude_proxy -X \
  -v lo='2026-12-16 00:00+00' -v hi='2026-12-17 00:00+00' < docs/measurements/project-work.sql
```

## Project lesson review

Each project has one review of its lessons that continues from its last one (mike#800). It reads the
new verdicts on the lessons that the project's sessions were given, settles what it can and rewords
a lesson that keeps reaching sessions it does not fit. It is one model call per review, made by the
worker `project_review` (`crates/mike-lessons/src/project_review/`) behind the `judge_lessons`
toggle, with the model of `judge_lessons.model` and one call of
`judge_lessons.maintenance_max_per_day`.

### When a project is reviewed

The worker looks every 15 minutes. A project is due with 20 verdicts waiting and 20 hours since its
last review, or one hour since it when that review could not take everything and 20 or more still
wait. The claim is a `state.project_work` row with purpose `memory_review`, with the fence, expiry
and retry times of the consolidation above. Any machine that can run the model may take it.

Which verdicts wait is defined once, in the view `state.project_verdicts_waiting`. They are those of
`decisions.independent_supply_verdicts`: what the session's own tool calls settled (#718, #1126). No
model's verdict counts, and no check by hand, whose writer is not proven. They are rare: 311 of the
14,089 lessons given from 20 November to 26 December 2026 have one, so a review can be weeks after the
last. They are read in the order `(judged_at, supplied_item_id)`, five minutes after the receipt became
available; a project without a review starts 90 days back. The position,
`read_judged_at` and `read_item_id`, moves only in the transaction that accepts an answer, so a
refused, failed or lost call reads the same verdicts again. A receipt that is revised gets a
new `judged_at`, is read once more and is marked as judged again. A session that is placed in
another project, other than by a merge, takes its verdicts with it, and those behind that project's
position are not read there; the counts of a lesson's sessions include them.

### What a request holds

| Part | At most |
|---|---|
| Instructions | 4,200 characters with the headings |
| The last assessment | 8,000 |
| Open questions | 10 questions, 4,000 |
| Findings of merged projects | 3,000 |
| Instruction files and check commands, by path and hash | 1,000, out of the room for evidence |
| New verdicts | 300 verdicts, 30 lessons to decide, and the room the other parts leave of 24,000 |

A lesson is settled when the last decision kept it. It is asked about again when its judged
session count doubles or falls below the count behind that decision, its text changes,
or a new `came_back` or `corrected_anyway` verdict concerns its present text.
Until then its verdicts take one line. When everything in a batch is settled, and no question on
those lessons and nothing of a merged project waits, the position moves on without a call.

### What is saved

An accepted review is a version in `state.actor_checkpoints` with `project_work_id` set: per lesson
the decision with the counts at that time, up to ten findings, the files, the ids of the questions
shown and a hash of the request. It holds at most 40 lessons. The oldest decisions leave first; they
stay in the older versions, where the next review still finds them. Open questions are rows of
`state.project_review_questions`, so no limit can drop one, and at least four of the ten places go
to the ones asked longest ago. No provider conversation is continued: two reviews of a project are
at least an hour apart, and a Claude conversation is only continued within 55 minutes.

### What the verdicts say

Following a lesson and being corrected on it are two answers, and the counts keep both. They are made
from `decisions.independent_supply_verdicts`, like the verdicts that wait: `came_back` is a session that
followed the lesson and was then corrected on what it says, so it counts as used and as corrected.
`corrected_anyway` is a lesson that was right and not followed. `not_applicable` is about who gets a
lesson, never about whether it is right. Only supplies of the lesson's present text count, however long
ago they were; a line break or an extra blank does not make another text. The nightly retirement
(`retire_by_outcome.sql`) reads the same view by the same rule, and leaves out `not_applicable`, sessions
kept out of evaluation and lessons that a draw may have sent. Neither reads the legacy view
`memory.lesson_verdicts`.

A `came_back` disputes the lesson. The request says in how many sessions a lesson was disputed, quotes the
operator's words from the newest ones (`correction` in the receipt's `evidence`), and shows a use beside
them when there is one. A dispute on a lesson that stays in use, whatever the review decided, is kept as a
finding, so many uses cannot hide it.

No receipt can say `came_back` or `corrected_anyway` yet: nothing writes `lesson_receipts.corrected`,
because nothing records which lesson a correction is about. Until something does, no lesson is disputed,
so a review withdraws none and retirement finds none that did harm.

### Who wrote a lesson

A review changes only generated lessons. `memory.lesson_authors` says who stands behind one: `person`
when the operator approved it, it came from a directive, or its text stands word for word in the
operator's own prompt, for the lesson itself or for a text it was rewritten from; `not_recorded` when
it was saved with `record_lesson` and nothing says by which session; `generated` otherwise. The source
`operator` is on every lesson saved with `record_lesson` and is no approval. The nightly retirement
reads the same function.

### Withdrawing a lesson

`withdraw` is for a lesson that was itself what the operator corrected. Code allows it for a generated
lesson of this project whose present text was disputed, and only when the answer cites a verdict of this
request that disputes it. A high use count does not cancel a dispute.

When no narrower wording holds, the accepting transaction sets `retired_at`, `retired_kind`
(`outcome`) and `retired_reason`. This stops fresh delivery, including on a prompt that matches,
while history keeps the wording and evidence. The same decision can cover an exact copy under
the same ownership and scope checks. A different wording needs its own evidence. Readers
on earlier versions see `watch` with the note "withdrawn from delivery" and the cited verdicts.
Clearing all three retirement fields restores eligibility. Either change refreshes the delivery
snapshot without assigning the text a new revision. The next promotion removes generated
rules and drafts that still include the retired lesson.

Copies that a review cannot change are named in a finding: the file that covers the lesson, a shipped
skill drafted from it, an instruction file that holds its text, and lessons known to state the same
rule. Their owner decides.

### Rewording a lesson

A review may reword up to two active, generated lessons for this project. Worked examples are
excluded. Each candidate must be disputed or have judgements from at least ten sessions with use
in at most a tenth of them. The accepting transaction checks the rule again. The new lesson supersedes the old
one through the same path as the shape pass (`shape_apply.rs`), with `decided_by = 'project_review'`,
and keeps its audience, placement and machine. A text that came from two rewordings in a row is not
reworded again. A review can also join two lessons that state the same rule into one new text that
supersedes both (#1056), at most two pairs a review: both are active, belong to this project, are
not the operator's words and not in the rules file, and reach the same sessions. A lesson to decide
is shown with the text of at most two known repeats. The saved entry says `reword` and names the other lesson
in `with`, so that a machine on an older build can read it. A proposal that may not be applied is kept as a finding, and when the embedder does
not answer the lesson is watched instead. The next review shows the new text's verdicts beside the
old text and its counts.

Every session reads the project's rules file (`.claude/rules/mike-lessons.md`), so no wording can limit
who gets a lesson that is in it. For such a lesson "reword" means taking it out: under the same rule,
without the limits of two a review and two in a row, the accepting transaction sets
`memory.lesson_routes.prompt_only_at`, and no new text is made. The saved entry says `keep` with
`prompt_only` and the note "taken out of the rules file", because a machine on an older build reads the
same review and knows no other decision. A text that a review wrote is given only for a prompt too.
Both are in the view `memory.prompt_only_lessons`; the next `learning_promote` run leaves them out of
the file and routes them to `injection`. Until then the file still has them, so no session misses one
in between. A new text starts from the record of the texts before it
([ARCHITECTURE.md](ARCHITECTURE.md), "Situation rule").

### When projects are merged

The merge closes the source's review and raises the fence of the survivor's, so a review in flight
there is dropped and read again with the merged evidence. The source's open questions become the
survivor's. Its last version is listed in `state.project_review_carries` until a review of the
survivor has read it: every finding's main point always fits for two merged projects, and a third
waits for the next review. Verdicts of the source on the wrong side of the survivor's position are
listed in `state.project_review_exceptions`, so each is read once. A source's settled lessons are
judged afresh, because another project's sessions are given them.

`GET /api/projects/{project}/state` shows the last review under `review`: the decisions, findings,
verdicts waiting, every open question and the reviews that came with merged projects.
`GET /api/state/project-reviews` lists the accepted versions since the last daily memory review, in
pages of at most 10,000 characters, for `scripts/memory-review`. The figures for a period come from
[project-work.sql](measurements/project-work.sql): it counts the times a seldom used lesson was given
between `lo` and `hi`, and what became of all rewordings decided before `hi`, with the sessions given a new text between `lo` and `hi` counted apart. Its figures for the first
seven days are in [project-work.md](measurements/project-work.md), beside the seven days before.

## Reading the progress of an actor

`state.actor_work` has one row per actor: how many pieces of work are ready, running, refused,
waiting, scheduled, left out, switched off or failed, the oldest ready age, repeated calls, p95
latency and cost over the last day, and what needs attention. `/api/mike/state` (`work`),
`/api/state/measures` (`actors` for a period), the Settings row "Work per session" and the Wright
check `scoped_work_stuck` read it. "Ready" means what the claim would take.

A new producer of session work adds three things with its claim: its worker record
(`session_jobs::Actor::spec`, listed in `serve/worker_specs.rs`), its claim's rules in
`state.session_work_standing`, and a case per rule in `session_jobs/tests/standing.rs`. The rule for a
used-up allowance is compared in `proposals_allowance_tests.rs`, which has the verdicts it reads.

## Verification and rollout

Run the [session state checks](measurements/session-state.sql) on omit to compare
the last 24 hours with the current backlog. Use the same time boundaries for all
calls, decisions and completed inputs. Count admission refusals separately from
missing results. A peer label in a briefing may still await client acknowledgement.

```sh
docker exec -i armitage-pg psql -U mike_adhoc -d claude_proxy -X < docs/measurements/session-state.sql
```

Add `-v hi='2026-12-16 23:32+00'` for the 24 hours that end at another time. The first table says
whether each machine ran a build with kept answers throughout the window. A window in which one did
not is no evidence for or against them.

Regression tests cover duplicate source updates, competing claims, a newer generation during a
run, stale completion, restart, withheld peers, failed refresh and shared final-call contention.
At constant active traffic, compare selection plans and memory with ten times the inactive history.
Measure useful results, duplicate/identical-input calls, oldest due age, refresh latency, provider
spend and state-write volume. Source tests are separate from fleet rollout and real-work evidence.
A merged change is not evidence that every machine is using it or that the consumer benefited.
