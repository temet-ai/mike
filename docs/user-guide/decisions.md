# Let a small model make mike's quick decisions

At many places mike has to answer a small question before it acts: does this message correct the
previous turn, would this lesson change what the session does next, does this mail need to wake a
session now. Until now mike answered those with keyword lists, thresholds or a larger model. With decisions
switched on, a small, fast model of mike's own answers the question instead. It runs on your own
server. Each place where mike asks is a decision point.

mike supplies the facts and acts on the answer. The question is always narrow, a yes or no or a
choice from a short list, and the model never writes a note or takes an action itself. A decision
changes what mike does, such as holding a lesson back or waking a session. It does not change what you
type or what Claude Code sends to Anthropic.

Decisions are off until you turn them on. The text a question needs goes to the address in
`local_answers.url`, which is your own machine unless you name another. See [Privacy](privacy.md).

Open **Settings** in the menu, then **Steering**, <http://localhost:9990/settings/steering>. The
**Decisions** section at the top holds the switch and the model's settings. The **Decision points**
section below it lists every point and how often its answers were right, week by week.

This is a fictional example. The `docs` session in `~/projects/site` is a small demonstration;
nothing here comes from a real capture.

## Follow the example correction

Continue the example from [Quickstart](quickstart.md). In the `docs` session Claude listed Homebrew
second on the install page, and you wrote "Put Homebrew first on the install page."

With the [judge](judge.md) on, mike labels the turn where Claude put Homebrew second. The **Turn
judge** point gives the model that turn and your next message and asks yes or no questions. Two of them
are whether your message names something the turn got wrong and whether it asks for the same thing
again. mike's own code turns the answers into the label, here a turn you corrected.

1. Open **Judge** and check that **Labelling** reads **On**.
2. Open the `docs` session a little later and find the turn before your correction. Its label says
   how you took it.
3. Open **Settings**, then **Steering**, and click **Turn judge** in the **Decision points** table.
   In the opened row, **Calls** went up for this week.
4. Treat the label as a model's judgement. If it is wrong, set the right one on the turn; the table
   compares the model's answers with the labels you set.

## Switch decisions on

1. Start the model's server. mike does not come with the model file yet, so you need one of your
   own, in the `.gguf` format that llama.cpp reads. From a checkout on a Linux machine,
   `scripts/install-local-judge <model.gguf> qwen3-4b-decisions-2` installs it, and it listens on
   `http://127.0.0.1:11437`. The name must be the one in the setting `local_answers.model`, or its
   answers do not count. For a server on another machine, add `--lan` to that command there, set
   `local_answers.url` to its address and switch on `semantic.allow_remote_embedding`. No key is
   needed.
2. Open **Settings**, then **Steering**, and switch on **Enabled** in the **Decisions** section.
3. Look at the **Decision points** table. A point that has not made a call in the last eight weeks
   reads **no calls**.

The switch applies to the next decision, with no restart. While it is off, no point calls the model,
whatever the point's own mode says.

## What you see when decisions are off

Where a status line is shown for decisions, **off: the decisions toggle is off** means the switch is
off. The table stays visible under a **Decisions off** note when earlier
calls exist, so you can still read their history.

With decisions off, every point but one falls back to the keyword list, threshold or larger model it
used before. A single call can also fail: the model is not running, is busy, takes too long (2.5
seconds where a session waits, up to 30 seconds for background work) or gives an answer mike cannot
read. A point that a session waits for then takes the old path for that one call. Background work,
such as judging turns, waits and tries again later. A failed call never blocks a session.

The exception is a lesson that opens with a situation ("When ...", "Before ..."). mike gives it for a
prompt only after the model has said that the prompt comes to that situation, so without an answer it is
left out. See [Lessons that open with a situation](memory.md#lessons-that-open-with-a-situation).

## Set a mode for one point

Each point has a mode. Click its row in the **Decision points** table and set it with the **Mode**
selector. A row shows **off** or **shadow** after the point's name, and nothing when the point is on.

- **On** is the default. The answer is acted on.
- **Shadow** records the answer and compares it with what happened, but mike does not act on
  it. Use it to watch a point before you trust it, or while you are debugging one.
- **Off** stops that point from calling the model.

The five points that belong to fleets read **set per fleet** instead of a selector. They are set in
the fleet's definition, under its `decisions` keys: `stop_check`, `wake_check`, `triage`,
`commit_message` and `effort`, each `off`, `shadow` or `on`. A worker can override them for
itself. See [Write a fleet definition](fleets/definition.md). The switch on the Steering page
still turns all of them off at once.

## See how well each point does

mike records every call: the question, the answer, how long it took and whether it changed
anything. There are two places to read the results.

- **Decision points** on **Settings**, **Steering**. Each row is one point and each column is one of
  the last eight weeks. A cell shows the share of answers that were right, then the number of
  labels, leaving out the labels written by mike's own model and by Jev, the outside model that
  mike used until 26 December 2026. When more than one model has answered at a point, each
  has its own line, with its name. With fewer than 10 labels it shows the number
  right out of the total, such as **3/4**. An empty bar means calls and no labels, and a blank cell
  means no calls. **1 finding** after a name is a problem the periodic review found.

  Click a row to open it. It shows each week's calls, the median time of a call and who wrote the
  labels. Below that are the last 14 days: **Applied** counts the answers that changed what mike did,
  **Failed** the calls without a usable answer. **Spend** is shown when a call cost something, which
  only calls to Jev did. The findings are written out at the end. Points mike no longer asks are in the last group, **No longer asked**.
- For a fleet, open the fleet, click a session, and read the **Decisions** group in the
  inspector.

### Do not mistake a score for proof

Compare a decision point with simple baselines, such as always answering yes or always answering
no, on the same labelled examples and question-set version. Better wording alone cannot supply a
fact the point did not have when it answered.

Read the label's evidence, sample size and whether it came from a replay or a later live
outcome. A high **Applied** count is not measured accuracy. Do not turn a point off or change its
threshold solely because one replay looks poor; first identify the fact or failure mode
that would justify a change and compare like-for-like results.

## Replay without overclaiming

Current post-alpha.5 source builds provide `mike decisions replay` to ask today's questions
about historical evidence and compare the answers with labels. It is not an offline dry
run. It calls mike's decision model at `local_answers.url` and sends it the reconstructed
context. It sends nothing
to a live session and does not establish how one would respond. Switching off live
decisions is not a promise that an explicitly requested CLI replay makes no model calls.

[The replay report in PR #333](https://github.com/temet-ai/mike/pull/333) reports improvements
on the same `claude_review` examples used to investigate the weak points, including 50/50
for text origin. Those are agreement results on that reviewed set, not independent accuracy estimates or proof of live prompt behavior. The report also
notes turn-judge variation between 37/50 and 38/50 on the same code. Keep an untouched
labelled set for a separate evaluation before generalizing an improvement.

Before running a replay, check `mike decisions replay --help` for the installed point names
and options. Choose a bounded `--limit` and, where useful, `--since`; without them the source
implementation considers all available history. `--out` is required and overwrites an
existing file, so choose a fresh private output path. The JSONL includes request context,
labels and answers, not just aggregate scores. Review and redact it before sharing.

The replay may reconstruct context rather than reproduce the original request exactly:

- Text-origin replay reads the captured request body and recomputes its signals.
- Leaf-judge replay supplements the report with captured command output and test names at
  its commit. `MIKE_REPLAY_REPOS` names a parent directory whose immediate children are
  searched for a repository containing that SHA, not a list of paths or a repository by
  itself. Missing repositories leave that reconstruction without freshly loaded test names.
  The output lookup uses a case-insensitive substring match on the command text within
  the previous 24 hours and is not scoped to the original session. Check that the selected output really belongs to the reported
  work before treating it as proof; a matching command is not unique provenance.

Read skipped-context counts, failures and any early-stop reason along with the score.
`agrees with current judge` is agreement with an earlier decision, not an independent
correctness label. Preserve the model, question-set version, source ids and reviewed
sample size when comparing runs. These are source-verified limitations, not a replay
performed for this guide or confirmation that an installed release includes the changes.

## What it costs and how it is limited

A call costs nothing but the time of the machine that runs the model. Background calls go one at a
time, so that a session's question does not wait behind them. `local_answers.model` names the model
and `local_answers.url` says where it listens. Settings are listed in [Settings](settings.md).

## If something looks wrong

| You see | What it means | What to do |
|---|---|---|
| **off: the decisions toggle is off** | The switch is off | Switch on **Enabled** in the **Decisions** section |
| A row reading **no calls** | No calls in the last eight weeks | Wait for the point to come up, or check it is not set to **Off** |
| A high **Failed** share in an opened row | The model's server is down, slow or busy | Check that it runs at `local_answers.url`; points that a session waits for use the old path meanwhile |
| **set per fleet** in an opened row | The mode comes from a fleet definition | Change it in the definition |

Related pages: [The judge](judge.md) for how turns are labelled, [Steering](steering.md) for the
notes a session gets, and [Fleets](fleets/README.md).
