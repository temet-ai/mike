---
title: The Improvement Loop
status: active
created: 2026-09-29
updated: 2026-12-27
summary: What mike does with a corrected turn — how a correction becomes a lesson, how a directive proposal is approved, what limits and grades a steering note, how an action's effect is measured honestly, and what the operator sees and does.
---

# The Improvement Loop

Every turn the judge labels `corrected` used to just sit in a table. This is what happens to it
now: it can become a lesson injected into later sessions, and every action this produces is
measured against its own before/after window — honestly, which mostly means saying "not enough
data yet" until the sample really is enough.

This doc is the plain-words summary for an operator or a later session. Source paths are
relative to `crates/mike/src/`.

## 1. What the judge marks

The turn judge already labels every turn with a `reaction`: `accepted`, `redirected`,
`corrected`, or a few narrower classes. Nothing here changes that judging — this loop starts
from a verdict the judge already wrote (`memory.turn_verdicts`) and asks what to do with the
ones marked `corrected`.

A `corrected` verdict only becomes eligible for the next stage once its turn is fully resolved:
the operator's own correcting message has to exist and be captured
(`memory.turn_facts.next_state = 'resolved'`) — a correction the judge inferred from a turn that
never got a human reply back isn't enough evidence to act on.

## 2. Correction → lesson candidate

A new background worker, the **lesson proposer** (`lesson_proposer/`), runs from
the quiescence worker's tick — every fifth tick (`quiescence_worker/`). Each tick it looks at corrected, resolved verdicts it
hasn't examined yet (`store/persistence/lessons/proposals.rs` does the selection;
`memory.lesson_proposal_evidence` records every verdict it has looked at, whether or not that
verdict produced a lesson).

A correction from a session that has no project (`(no project)`) waits, because a lesson there reaches
no session. It is queued again when the session gets a project. A lesson is written into the project
the session is in at that moment, so a session that moved after its correction was picked gets the
lesson in its new project.

**Gate before it even asks a model:** the verdict's own confidence must be at least
`judge_lessons.min_confidence` (default `0.7`). Below that, the verdict is recorded as examined
and nothing else happens.

**What it asks a model:** the operator's ask, the assistant's ending, the operator's correcting
message, the judge's own rationale, and up to three similar earlier corrections
(`semantic::Retriever`, so a repeated pattern shows up as reinforcement rather than noise). The
model is also shown the full text of the three closest Claude Code memory files and project skills
of the project, as data, and when one already states the rule it leaves `rule` empty and names the
file in its reason (`docs/PROJECT_KNOWLEDGE.md`, "What the lesson proposer sees"). The
model answers whether the correction generalises into a rule, and what kind it is
(`correction` / `convention` / `warning` / `preference`). If it answers "no" (`rule: null` —
the correction was specific to that one turn, not a standing rule), nothing is written beyond the
evidence row.

**Write-time decision:** before writing a new lesson, the proposer embeds the candidate rule and
looks up the project's own active lessons within cosine distance 0.25 (at most five;
`lesson_proposer/relate.rs`). For every accepted rule, with or without
neighbours, one model call (reserved from the same daily budget, role `lesson_proposer`) is shown
the new rule, every neighbour in full and the project's closest memory and skill text, and
decides the lesson's home (below) and, per neighbour, `store` (unrelated, keep both), `skip` (already said), `update` (same fact,
the new text wins), `merge` (complementary, one lesson replaces both) or `contradicts` (cannot both
be true). Distance alone never decides: "X is broken" and "X was fixed" are near-duplicates in
embedding space, so the prompt tells the model to prefer `update` over `skip` and
`contradicts` over `update` when unsure. The decision is written as a `memory.lesson_relations`
row of method `write_time` and status `proposed`:

| Decision | What is stored | Relation |
|---|---|---|
| `store` | the new lesson | none |
| `skip` | no active lesson; the text is kept as an archived duplicate (`duplicate_of_id`), the correction counts as evidence for the neighbour (`consolidation_count`) | new → neighbour, `recurs` |
| `update` | one new lesson holding the model's replacement text | replacement → neighbour, `supersedes` |
| `merge` | one new lesson holding the model's replacement text | replacement → each merged neighbour, `refines` |
| `contradicts` | the new lesson, beside the neighbour | new → neighbour, `contradicts`, never applied |

Mike validates the model's answer: a decision about a lesson that was not shown is ignored, a
replacement that is empty, longer than `lessons.shape.max_chars` or not rule-shaped turns the
update or merge into a plain `store`, and a failed or refused model call leaves the saved
proposal pending for a backed-off retry instead of writing anything, so a model outage cannot
archive a source or create an untraceable duplicate. The relation's `evidence_json` carries the
verdict, the new source turn, and the related lesson's source, creation time, turn and session.

Once per nightly hour one machine runs the installation's lesson upkeep
(`lesson_worker/nightly.rs`, role `lesson_upkeep`), which does two things with relations.
It confirms every `proposed` write-time relation whose lessons are all judge-written, once the
replacement has been promoted to `daily` or `long_term` (the same reinforcement rule judge
lessons already use; the evidence behind the replaced lessons counts toward it). A relation that
touches an operator lesson stays `proposed` until the operator confirms it on the existing
relation endpoint, and `contradicts` is never confirmed automatically. It then applies every
confirmed `supersedes`, and write-time `refines`, relation whose replacement is injectable:
the replaced lesson is archived as `superseded` with its text kept, its evidence rows are
re-pointed at the replacement, its other relations are copied onto the replacement, and the
relation's `evidence_json` records how many evidence rows moved and how many injections the
replaced lesson had (`moved_evidence`, `inherited_injections`). Injection rows stay on the
archived lesson; the relation is the link between the two histories.

**Rule shape:** a lesson is a durable instruction, not a status report. `record_lesson`, the
proposer and a scan on the proposer tick check every lesson (`lesson_shape.rs`):
over `lessons.shape.max_chars` characters (default 500), opening with a status word (Satisfied,
Left unmet, Done, Built and similar), naming a session uuid or an early commit sha as its
subject, or carrying a `verifier:` topic. A flagged lesson is accepted whole, recorded in
`memory.lesson_shape_findings`, held at `raw`, kept out of consolidation, auto-promotion and
injection, and the `record_lesson` result says why in its `shape` field. A lesson that
`record_lesson` stored or the operator approved is never held or archived for its wording, only for
its length. While the decision point `lesson_shape` is on, any other lesson worded like a status
note stays unread until the point has answered whether it states a rule (#1050). The shape pass
(`lesson_proposer/shape_pass.rs`, at most three lessons per tick, reserved from
the proposer budget) rewrites it into up to four rules with a `supersedes` relation of method
`rewritten` to the original, which is archived as `superseded` with its text kept. A
`verifier:` carryover note, or a status-shaped text the model finds no rule in, is archived as
`not_a_lesson` and written to its session's notebook as a `handover` note. Three failed attempts
leave the lesson as it is (`kept`) and release it, and so does the nightly upkeep for any hold the
pass has not resolved within 14 days. With the `judge_lessons` toggle off nothing runs the pass,
so nothing is held: the lesson is recorded as `kept`, injected as written, and the
`record_lesson` result says the proposer is off. The pass applies to lessons already in the
store as well: an over-length `long_term` lesson keeps injecting until its rewrite replaces it.

**Placement:** a lesson has one home, and each home has one job so that none of them compounds
into text nobody can manage: a `rule` is a short constraint tied to file paths (proposed to the
operator for `.claude/rules/`, never written by mike); a `skill` is a procedure for a recognisable
situation; an `agent` is a persona, who the agent is and how it decides (proposed to the operator
for the agent definition, never written by mike); `memory` is a fact or correction recalled when
relevant; `nowhere` means a memory file or skill the proposer was shown already covers it. The
write-time call returns the home in the same answer as the store, skip, update or merge decision
(`placement`: `home`, `covered_by`, `reason`, `persona`), and it is stored on the lesson
(`memory.lessons.placement_id`, `placement_covered_by`, `placement_reason`). Mike checks the
answer: `covered_by` is kept only when it names a document that was shown, `agent` is kept only
when the model also says the text is persona (a how-to said to one agent becomes `memory`), and
`nowhere` is honoured only with a shown document that covers it, in which case the lesson is not
stored and the correction is kept as evidence naming the document. Lessons written without a
placement (`record_lesson`, rewrites, lessons older than the migration) are placed by the
placement pass on the proposer tick (`placement_pass.rs`, at most five per tick, from the same
budget, three failed attempts stop a lesson). The model is shown the project's closest memory
files and skills from the project-knowledge index, and its closest rules and agent definitions read
from the checkout on this machine (`file_guidance.rs`), so any of the four can be named as
covering a lesson.

Only lessons placed as `skill` feed skill drafts and the promoter's topic skills, so rule-shaped
and persona lessons never reach a skill, and an agent-scoped topic produces a `<topic>-<agent>`
skill only when its lessons are placed as skills and all belong to that one agent. The weekly
learning audit lists the `rule` and `agent` lessons in full as proposals for the operator.

### When a model needs fewer reminders

The weekly learning audit shows `model_guidance`. The lesson cache uses the same 30 days of
evidence and refreshes it every five minutes. Each model version starts from ordinary delivery.
The comparison is specific to the project, revision, client and kind of work. Related attempts at
the same issue, run or task count once. A different model inherits none of the previous results.

Only generated project corrections and conventions with observable outcomes can enter the
comparison. The selector leaves standing instructions, approvals, safety constraints, preferences,
warnings, worked examples, explicit recall and skills alone. It changes no lesson text or placement.

A placement suggestion can name mike's generated rules file even if the reminder never went
into that file. A prompt reminder with that suggestion can enter a comparison. To count work
as unaided, mike checks the recorded file for the session and its predecessors. Missing or
late records, a linked copy or matching wording leave the result unknown. A failure or a
correction can still stop the comparison.

The audit separates three kinds of evidence.

* **Actions.** A successful call by the same agent earlier in the turn counts even if it ran only
  once. Mike checks that the result arrived before the reminder. Two verified tasks without help
  or three verified uses with help start a comparison.
* **Task results.** For advice with no action mike can check directly, three independent tasks
  with passing checks after delivery can start a comparison. These results show that the task
  can be measured. They cannot establish that anyone used the advice.
* **Assignments.** A launcher can explicitly assign the job a hint concerns to someone else.
  Mike compares successful issues for the same model and assigned role. After two without that
  hint and one with it, mike offers the hint about once in five when a new brief clearly assigns
  that job to another worker again. A mixed or unclear brief gets ordinary treatment.
  This says nothing about whether the model can perform the other worker's job.

A comparison withholds an otherwise selected hint on about one task in ten. Mike checks both
sides of the draw against actual delivery. After five verified successes when withheld and two
when sent by a draw, mike offers the hint on about one task in five. The counts must come from
the same measure. Ordinary deliveries cannot stand in for the sent side of the experiment.

A task needs a passing check after its last change. For task comparisons the check also has to
follow the delivery decision. Missing results and exposure through another copy cannot establish
a success without help. A failed final check in a task comparison, a known miss or a correction
restores ordinary delivery on refresh. Redirections leave the result unknown. A client that
omits the model at the start of a turn gets ordinary delivery. After a tool call mike can use the
model it saw on the main request. No estimate here establishes time saved or why work succeeded.
For a prompt, the client sends the exact model in the optional `model` field of
`/api/lessons/for-prompt`. A name like `opus` cannot identify a version. Mike records
each comparison in `decisions.lesson_draws` with stage `model_need`. A comparison listed
in the audit needs a matching delivery opportunity before the first draw appears.

In `mike-lessons/src/model_need/`, `eligible.sql` selects optional guidance, `events.sql`
collects observations, and `evidence.sql` checks outcomes and exclusions. Both the weekly
report and the delivery cache use the result.

### Learning from a successful step

Run `mike learning-audit --end <RFC3339> --output <directory>` to inspect a week of captured
work without changing what anyone receives. In `latest.json`, `discoveries` links the calls
behind a recovery, a change of method or a verified first attempt. A tool can exit successfully
while reporting failed tests. A passing check can also be worth studying when the rest of the
task failed. `overtaken_advice` follows earlier guidance past a later result. Check the actual
checkout before concluding that a workaround has expired.

In the same report, `data.permission_questions` links a supply to a possible action and
a later question about permission. It reads the opening 600 characters of an operator
prompt, looks back through at most three previous operator turns and checks older
injection receipts as well as supplied items. Inspect those links to see which instructions
applied and whether the action actually occurred. No lesson is withdrawn on this signal.

The background proposer uses the same discovery code. It keeps the trigger, method, proof and
limits together under a project-local `technique:` topic. The first example is searchable.
Offering it at a prompt requires independent corroboration, a matching situation and room in the
existing allowance. The selector can leave it out if the method is already present. A worked
example describes prior work and conveys no permission to act.

The code is `lesson_proposer/techniques/`. Once an hour it searches the last three days first.
Spare places go to one older three-day window, rotating back through 180 days. Both searches
share four places, one per session. Within each window Mike first tries to cover each
kind of success. Among those candidates it favours projects with fewer places so far
this hour, counting both windows. Evidence stays with its own project.
Recent work can use up to half the day's call allowance
for drafting. Older work gets a turn while less than a quarter has been used. Its search
times out after a minute. The pass reports `older_found` and `older_drafted` separately.
Mike leaves out redirected or corrected turns, excluded sessions and held-out evaluation
examples. Calls that open a
credential store never reach the model, and keys, addresses, accounts and home folders are taken out of
the rest. A draft is kept only when it quotes the call that carried out the method and a later result that
shows it worked, both found word for word in what was captured. A draft that gives an order, claims a
permission, skips a check or holds a private detail is turned down with a code such as
`proof_not_in_the_results`, and none of its text is stored.

A second call compares the example with the nearest five lessons and the project's own files. The same
method backs the example that exists, and one already covered is turned down. When it disagrees with a lesson, both stay and a
proposed `contradicts` relation records it. The example is offered only
after two independent sessions, or `judge_lessons.auto_promote_min_evidence` when that is higher; `0`
offers none. A session is not independent when it continues a session already behind the example, shares
its run or issue, or was shown the example. Mike also looks for a handoff through a project
memory note. A successful write followed by a read in the other session before its proof
can link the two. A resumed session inherits earlier reads up to the time it resumed.
Clearing the context breaks this link. This covers native file tools and some explicit shell
calls. A shared index or two reads alone do not establish a handoff.

The same database function, `memory.worked_proof`, checks the evidence when Mike finds,
retries, saves and uses an example. A held-out turn anywhere in the range disqualifies
that proof. A correction or redirection matters when it concerns a step the example used.
If the source loses its proof, the example leaves delivery and skill drafts. If a supporting
session loses its proof, only that session stops counting.

A worked example can support a skill draft but never start or reopen one. When
a topic with at least two lessons of its own is drafted, the author and the reviewer also read up
to three examples, marked `optional worked example`. Each must be proved independently in two
sessions, hold for the whole project, be neither disputed nor replaced, and have its nearest lesson
in that topic (`skill_draft_examples.sql`).

**Skill budgets:** a project gets at most one mike-written skill per purpose. The purpose pass
(`purpose.rs`, on the proposer tick) moves the skill-placed lessons of a topic whose words overlap
an existing topic of the same project onto the surviving topic (the shipped one, then the larger),
so a new draft for the same purpose patches that skill instead of adding another; the promoter
holds back any overlapping topic that is still separate. The promoter
(`mike learning promote`, `crates/mike-lessons/src/lesson_promotion/`) also keeps each project at or under
`lessons.skills.max_per_project` skills (default 12): before a new skill ships past the cap it
retires the shipped skill with the fewest loads in the last 30 days (then the oldest), never one
shipped in the last seven days, and holds the new skill back when none can be retired. The audit
reports lessons by placement and each project's skill count against the cap.

**What sessions left out:** when a program outside mike holds a session before it stops, the session
often finds something it had missed. The proposer reads those finds too, but writes a lesson only for
what repeats: one find waits until another session, in any project, leaves out the same kind of step
within 30 days. Distance only picks what is compared: the nearest five waiting finds of other sessions
and the nearest five lessons, all within 0.6. A second call then says for each whether it is about the
same kind of step, and writes the one rule that covers the finds that are
(`finish_check_lessons.compare_prompt`). A lesson that exists and says it already gets the evidence and
keeps its text. A lesson the operator wrote for one project is compared only with that project's finds.

A lesson whose finds all come from one project stays in it. When they come from two or more projects,
or from a session without one, the lesson is shared: its topic becomes `shared:<topic>`
(`shared:before-stopping` when it had none), and every project gets it. While `recall_injector`
is on, it is left out on a machine where one of the user's own rules already says it. The prompts say
that the text is the session's own finding, so a lesson from it does not claim that the operator said
anything. Finds have their own daily call limit, `finish_check_lessons.max_per_day` (default `100`, `0`
reads none). `mike finish-check-lessons` prints the groups, the lessons it would write, the distances
and what the model refused, and writes nothing.

**Automatic promotion:** a lesson candidate starts at stage `raw`. Once its backing evidence (the
original correction plus every reinforcing one) reaches `judge_lessons.auto_promote_min_evidence`
(default `1`), the proposer promotes it to `daily` itself, with a `config.change_log` row recording
that the decision was the judge's. With the default a lesson is tried in matching sessions as soon
as it is written, and each proposer tick promotes candidates that were left waiting. A value of `0`
makes every candidate wait for the operator on the Improvement page.

**Trimming:** a project over `lesson_worker.max_lessons_per_project` loses only lessons that were
tried without being used (five or more judged deliveries, none used) and lessons that were never
supplied in 30 days and are in no standing file. All of this is on `/settings` under "Lesson proposer" (`judge_lessons.*`, defined in
`settings/meta_improvement.rs`).

**Cost control:** `judge_lessons.max_per_day` (default `40`) caps how many corrections the
proposer will examine in a day, each examination being at most one model call
(`LlmRole::LessonProposer` in the usage ledger). The two lesson maintenance passes, the rewrite of
over-long lessons and the placement of lessons, keep their own daily count in
`memory.lesson_proposer_daily_budget.maintenance_consumed`, limited by
`judge_lessons.maintenance_max_per_day` (default `400`), so a backlog of maintenance never uses up
the calls for new corrections. When a maintenance pass is refused a call, by that count or by the
call limiter, the proposer logs it at info level at most once an hour per pass and the
`llm_role_health` row on the home page names the pass, the time and the setting to raise.

The whole thing sits behind the feature toggle `judge_lessons` (default **off** — it sends turn
text to a model, so the default-off rule for egress applies;
`feature_toggles/mod.rs`). Turning it on is the operator's choice; the toggle's default stays off.

## 3. Approving a candidate, or a directive proposal

A lesson candidate at stage `raw` needs a decision:

- **Approve** (`POST /api/improvement/lessons/{id}/approve`, editable text) sets the lesson's
  stage to `daily` — the same stage the automatic-promotion path uses — so the very next
  snapshot of the `lesson_cache` worker includes it for injection into later sessions of that project.
- **Reject** (`POST /api/improvement/lessons/{id}/reject`) takes a reason:
  `not_a_correction`, `too_specific`, `wrong`, or `other`. Rejecting with `not_a_correction`
  additionally writes a **gold** reaction label on the turn (through the existing gold-label
  write path) — the judge was wrong to call it a correction at all, and that correction feeds
  back into how the judge itself is scored, not just this one lesson.

A **directive proposal** (an instruction the operator gave more than once —
`memory.directive_proposals`, unrelated to the judge) reaches a lesson the same way once approved: `POST /api/directive-proposals/{id}/approve` writes one
lesson per target project, stage `daily` from the start (the operator already decided, so there
is nothing to consolidate first), links the lesson back to the proposal
(`memory.directive_lessons`) so the "What happened" feed can say which lessons a directive
produced, and logs `config.change_log`. Rejecting a directive proposal takes a free-text note and
archives it — no gold label, since a directive proposal was never a judge verdict to begin with.

Both approval paths are deliberately **not automatic**: a judgement that only marks a turn is
cheap, but once it becomes a lesson it reaches every later session of a project, so one
correction proposes and only a repeated correction (§2's auto-promote rule) acts without the
operator.

### What a fleet seat learned reaches the next run

A fleet seat can mark a session note `data.carry: true` (with `data.discipline` when the lesson
is for another discipline, and `data.line` for the one line to carry). mike makes it a lesson
candidate for the project and that discipline, tagged `carry:<slug of the title>`, and it waits
in the same approval queue as a correction (source `carry`). Approving it puts it, one line, into
that discipline's template when a later fleet is warmed. Beside each item the queue shows two
counts: the runs it was given to, and the later findings that carry its tag. An item whose count
of later findings keeps rising is a problem that came back. mike only counts: it marks nothing,
decides nothing from the counts, and the lesson worker never rewrites a carried line. See
[`LAUNCH_DOMAIN.md`](LAUNCH_DOMAIN.md) for the run record written when a fleet closes.

## 4. What limits a steering note, and how it is graded

A steerer's note is the other way mike acts on a session while work is under way. Two rules keep
notes few and show whether they were right:

**The limit on notes per session.** A session that has already received its limit of steering notes
inside the window (`steerer.session_note_limit`, three in an hour by default, counting every
steerer) gets no more until the window moves on, and no steerer's model is asked about it. The rule
is `steerer/note_policy.rs`.

**The label from the session's whole reply.** The reply labeller waits for the turn that carried the
note to end, reads everything the session wrote from the note to the end of that turn (labeller
`reply-labeller-v2`, `steerer/reply_label/`), and replaces any label an older labeller version wrote
in the last 72 hours. The operator can also mark an evaluation "right" or "wrong"
(`POST /api/steering/evaluations/{uuid}/label`), which writes `label_source = operator`. A steerer
whose labelled notes are mostly wrong is switched off (`steerer/reply_label/demotion.rs`).

## 5. Measuring an action's effect, honestly

Every lesson and directive gets an effect reading. It is observational: nothing splits which
sessions get an approved lesson and which don't, so there's no control group to compare against.
The reading is a **before/after corrected share**: the corrected share of judged turns in the
lesson's own project in the 14 days before it went live (promotion to `daily`), versus the 14 days
after, reported with a 95% Newcombe (Wilson score) interval
(`store/persistence/improvement/effect.rs`, `interval.rs`). The read point is at least 20 judged
turns on both sides — below that, the page says **"Not enough data yet"** with the sample size,
never a bare percentage. Above it, a reading says "fewer corrections" only when its interval
excludes zero. The page states plainly that this is a before/after comparison, not a controlled
trial — other things can move in the same window.

The weekly corrected-share trend (overall and per project, from the existing `eval.rates`
`base_rate` rows) sits alongside the actions on the same page, with a marker for the week each
action happened — but it is a trend, not a claimed effect, and the page says so once, not per
row.

### A lesson's own sessions

The supply-verdict pass says for each session that was given a lesson whether it used it. Each
project's review (mike#800, [SCOPED_WORK.md](SCOPED_WORK.md#project-lesson-review)) reads the new
verdicts beside its last assessment and decides to keep the lesson, to watch it with a question that
would settle it, or to reword it so that it opens with the situation it applies to. This is the only
step that acts on `not_applicable`: retirement by outcome leaves those verdicts out. A rewording
is followed up: the next review is shown the new text's verdicts beside the old text and its counts.
Following advice and having to correct it can happen together. A `came_back` verdict counts
in both columns. A `corrected_anyway` verdict means the advice went unheeded. The review checks
the wording that went out and distinguishes a tool save from evidence that a person endorsed it.
When a cited correction disputes the current generated wording and no narrower version holds,
review can retire it from automatic delivery and trace copies. The evidence stays searchable.
Advice that only needs tighter placement can still move from standing rules to matching prompts.
Skill retirement for excess corrections needs at least ten judged turns in each group. A load
by itself provides no outcome.

In the weekly audit, `exposures.comparisons` starts from situations the selector actually
recognised. It separates delivery, withholding and a withheld lesson that went through in the
existing random sample. Look at missing outcomes and prior exposure before comparing similar
tasks. The groups can differ for other reasons, so the figures cannot establish time saved.
The daily review receives the project reviews since its last run. When a new weekly report
falls in that window, it can use up to two examples within its usual sample, one with later
supplies of an earlier lesson and one without an earlier lesson.

## 6. Where this lives, and what the operator does

**Sessions › What the judge did** (`/sessions/improvement`) is the landing page: what mike did
with the turns you corrected, what still waits on you, and whether you're being corrected
less. A summary strip sits on top, then four parts: **Waiting for you** (tabs for lesson
candidates and directive proposals — approve or reject them right there; the open tab is in
`?waiting=`), **What you keep saying** (instructions
you repeated, also in other words, from `/api/improvement/repeats`; messages of one session within an
hour count as one time, a model says which messages mean the same with at most
`repeats.calls_per_day` calls a day (default `40`, `0` asks none); the page shows the last result at once and renews it
behind when it is 15 minutes old, and says how old it is once that is more than a day), **What
sessions had left out** (what sessions
found missing when they were held before they stopped, by week and as a list, from
`/api/improvement/finish-checks`; [finish-checks.sql](measurements/finish-checks.sql) counts the
same over the captured requests) and, in a side rail, **Is it getting better** (the trend and the
per-action effect table). The page is drawn at once and each part fills in when its own request
answers; a part that fails says so in its place, with a Retry of its own.

[asked-again.sql](measurements/asked-again.sql) counts, per week, four things the operator says in
different words each time: that his machine is slow because
of what sessions run, "where are we?", a plain "do it" after a session asked whether to finish, and
that text on a screen is not plain. Read it to see whether a change that should end one of them did.

**Sessions › What the judge did › One lesson** (`/sessions/improvement/lessons/[id]`) is a
single lesson, waiting or decided. The line under the title says what its state is and what can
still be done in it. Below it stand the rule (editable while it waits), every turn the lesson came
from, similar earlier corrections and, once it is live, how many sessions got it, how many uses
were judged and from how many on its effect is shown. Each turn is a row that opens to the whole
ask, answer, and find or correction; the fullest find or correction comes first, then the newest.
All of it is one call, `/api/improvement/lessons/{id}`: it sends the newest 50 turns and counts the
others in `cases_left_out`. A rule rewritten from a long lesson shows the corrections that one of its
sister rules holds, as `memory.lesson_backers_v` has them.

**Sessions › Judge** (`/sessions/labelling`) is the page for how accurate the judge is and what
it costs; its introduction links to "What the judge did". Accuracy runs and their label review
live under it (`/sessions/labelling/accuracy`).

## 7. What this deliberately does not do yet

- **Directives without a project.** Approving a directive proposal requires at least one
  target project (`target_project_ids` must not be empty), so a directive with no associated
  project cannot be approved.

## 8. Settings that govern the loop, with shipped defaults

| Setting | Default |
|---|---|
| Feature toggle `judge_lessons` | off |
| `judge_lessons.min_confidence` | 0.7 |
| `judge_lessons.max_per_day` | 40 |
| `judge_lessons.auto_promote_min_evidence` | 1 |
| `judge_lessons.maintenance_max_per_day` | 400 |
| `lessons.shape.max_chars` | 500 |
| `lessons.skills.max_per_project` | 12 |
| `steerer.session_note_limit` | 3 per hour |

Every one of these is a live `/settings` value, changeable by the operator at any time.
