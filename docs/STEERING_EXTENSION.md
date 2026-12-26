---
title: Adding a steerer, a judge question or judge context
status: active
created: 2026-10-05
updated: 2026-12-26
summary: The shared pieces every steerer and judge uses to decide, word, send and grade a note, and where a new one plugs in.
---

# Adding a steerer, a judge question or judge context

## What this gives you

A new steerer, a new question at the end of a turn or a new piece of context for a judge takes
one small change in one named place. It then obeys the same limits, speaks in the same voice and
is graded by the same labels as everything else that sends a session a note. Nothing about
"may this note be sent" or "what does the judge know about this session" is written twice.

## The shared pieces

| Job | The one place | What it gives |
|---|---|---|
| May this note be sent to this session now | `crates/mike-features/src/steerer/note_policy.rs` | `before_judging` (the per-session limit and the quiet period after a wrong note), `after_verdict` (is the note needed enough), `stop_before_quorum` (the order of checks on a verdict). One set of reasons: `session_note_limit`, `quiet_after_wrong_note`, `need_below_level`. |
| Which notes count | `session_notes_since` in `store/persistence/steering/recent_delivery.rs` | Notes from any steerer that were delivered, pushed or are still waiting, as of a moment, each with how the session took it. |
| How much a note is needed | `Need` and `NEED_RUBRIC` in `steerer/verdict.rs` | Low, medium or high. The judge returns it with its verdict. |
| What the judge knows about the session | The dossier's steerer sections: `SteererSection` in `dossier/view/types.rs`, rendered in `dossier/render/steerer.rs` and `steerer_notes.rs` | Named sections, loaded as of a moment, cut to a budget by one allocator. |
| The words around a note | `steerer/inject.rs` (`build_steering_block_with`, `REPLY_LINE`) and `NUDGE_WORDING` in `steerer/verdict.rs` | The frame every note is delivered in, and the rule a judge follows when it writes one. |
| Was the note right | `steerer/reply_label/` | Writes `outcome_label` on the note's evaluation row, which is what the quiet period and the switch-off rule read. |

## With and without tether

A steerer's note reaches every session the same way: the steerer stage adds it to the session's next
request, or pushes it. tether, a Claude Code mod that brings mike's lessons, mail and threads into a
session, takes over only the mail of that stage (`mailbox_served_by_client` in the manifest), never the
notes. So a new steerer needs nothing for tether. What tether serves and what mike does without it:
[`ARCHITECTURE.md` §4.7](ARCHITECTURE.md#47-client-served-stages-temet-aimike-private442).

## A new steerer

A steerer is a row in `steering.steerers` with a prompt, an invocation and a rollout. It runs
through `steerer/fleet/steerer_eval/`, so it already gets the limit, the need grade, the
session's dossier block, the note frame and the reply labeller. Add the row through
`POST /api/steerers`; start it with `config.rollout = "shadow"`. Its prompt must say when to
answer low, medium or high only where the general rubric is not enough.

Write no code for limits, earlier notes, operator reactions or wording. If the steerer seems to
need one of those written again, the shared piece is missing something: change the shared
piece.

## A new question at the end of a turn

Where it goes depends on what its answer does.

- **The answer can become a note.** Make it a steerer with `trigger_point = 'turn_end'` and put the
  question in its prompt. For example, "did this turn start a server and leave it running" is one row,
  not code: it runs once per finished turn and keeps every limit above. When a keyword can rule out
  most turns, set `invocation = 'pattern'` so that no model is asked about them.
- **The answer is a fact about the turn.** Put it with the turn judge, which already asks the decision model fixed
  questions about each finished turn. For example, `backed_by_a_check` ("does the end of the turn show
  the result of a check that was run") is one entry in `analysis/judge/jev/questions.rs`, read by
  `analysis/judge/jev/compose.rs`. A changed set of questions gets a new `QUESTION_SET` version, so
  that answers to different questions are never scored together.

## New context for a judge

1. Add a variant to `SteererSection` and a name for it in `dossier/view/parse.rs`.
2. Say what it loads in `Needs::for_section` (`dossier/view/types.rs`). If it reads something
   the dossier does not load yet, add the load to `dossier/view/load.rs`, as of the moment.
3. Render it in `dossier/render/` as an `AllocSection`: a heading constant and a body. Use
   `SectionBody::List` for a list written oldest first and `SectionBody::NewestFirst` for one
   written newest first, so a cut drops the right end.
4. Add it to `every_section()` in `crates/mike/tests/integration/dossier_view/sections.rs`.
   That test fails if the narrow load renders differently from the full dossier.
5. To show it to every steerer's judge, add it to `session_sections()` in
   `steerer/fleet/session_block.rs`.

## A new producer of notes

Anything that would create a row in `steering.interventions` outside the steerer path above must
ask `note_policy::before_judging` and `note_policy::after_verdict` and record the reason when it is
refused. Today one file creates such rows: `steerer/fleet/intervention.rs`.
