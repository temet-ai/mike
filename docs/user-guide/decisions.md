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
`local_answers.url`, which is your own machine unless you name another. At points whose answers
nothing else checks, up to 10 stored decisions a day also go to a Claude model for
[a second answer](#what-shows-that-an-answer-was-right). See [Privacy](privacy.md).

There are two places to go:

- **Decisions** in the menu, under Insight, <http://localhost:9990/decisions>, lists every decision
  point: how often it was asked, how long an answer took and what shows that the answers were right.
  Each point has a page of its own, where you set its mode.
- **Settings**, then **Steering**, <http://localhost:9990/settings/steering>, has a **Decisions** section
  with the switch for all of them and the model's settings.

This is a fictional example. The `docs` session in `~/projects/site` is a small demonstration;
nothing here comes from a real capture.

## Follow the example correction

Continue the example from [Quickstart](quickstart.md). In the `docs` session Claude listed Homebrew
second on the install page, and you wrote "Put Homebrew first on the install page."

With the [judge](judge.md) on, mike labels the turn where Claude put Homebrew second. The **Turn
judge** point gives the model that turn and your next message and asks five short questions. Two of them
are what your message does with the turn (corrects it, accepts it, or moves on to something else) and
how much of what you asked was done. mike's own code turns the answers into the label, here a turn you
corrected.

1. Open **Judge** and check that **Labelling** reads **On**.
2. Open the `docs` session a little later and find the turn before your correction. Its label says
   how you took it.
3. Open **Decisions** and click **Turn judge**. **Asked** has gone up.
4. Click the point's **Decisions** tab, then the time in the newest row that names the `docs` session.
   The page shows the facts the model was given, what it answered and what mike did with it.
5. Treat the label as a model's judgement. If it is wrong, set the right one on the turn. If the model's
   answer was the cause, [mark it as a mistake](#mark-a-mistake).

## Switch decisions on

1. Install a model. On a Linux machine with a graphics card that has 2 GB of memory free, run this in
   a checkout of mike:

   ```bash
   scripts/install-decision-model
   ```

   It downloads the model d1-2B (1.1 GB) and llama.cpp, the program that runs it (30 MB), and sets up
   a service on `http://127.0.0.1:11439`. The model loads at the first question, in about 15 seconds,
   and leaves the graphics card again after 30 minutes without one. No key is needed.

   Then tell mike about it. Open **Settings**, then **Steering**, and in the **Decisions** section set
   **Address of the local model** to `http://127.0.0.1:11439` and **Name of the local model** to
   `d1-2b`. While the name differs from the one the server gives, its answers do not count.

   For a server on another machine, run the command there with `--lan`, set the address here
   to that machine's, such as `http://my-server:11439`, and switch on
   `semantic.allow_remote_embedding`. The port has no password, so use it only on a network you
   trust.
2. Open **Settings**, then **Steering**, and switch on **Enabled** in the **Decisions** section.
3. Click **Open** beside **Decision points** in the same section. The **Decisions** page opens. A point
   that no work has reached yet reads **Never asked** and is **Inactive**.

The switch applies to the next decision, with no restart. While it is off, no point calls the model,
whatever the point's own mode says.

## What you see when decisions are off

The **Decisions** page shows **Decisions are off** at the top, with an **Open settings** button that takes
you to the switch. Every point reads **Inactive**. Figures from earlier calls stay on the page, in grey.

With decisions off, every point but one falls back to the keyword list, threshold or larger model it
used before. A single call can also fail: the model is not running, is busy, takes too long (2.5
seconds where a session waits, up to 30 seconds for background work) or gives an answer mike cannot
read. A point that a session waits for then takes the old path for that one call. Background work,
such as judging turns, waits and tries again later. A failed call never blocks a session.

The exception is a lesson that opens with a situation ("When ...", "Before ..."). mike gives it for a
prompt only after the model has said that the prompt comes to that situation, so without an answer it is
left out. See [Lessons that open with a situation](memory.md#lessons-that-open-with-a-situation).

## Set a mode for one point

1. Open **Decisions** and click the point's name.
2. On the **Overview** tab, find **Now in use** and choose a **Mode**:
   - **On** is the default. mike acts on the answer.
   - **Record only**: mike asks and stores the answer, and does nothing with it. Use it to watch a point
     before you trust it.
   - **Off**: mike does not ask.
3. Go back to the list. **record only** or **off** now stands after the point's name. A point with
   neither is on.

The five points that belong to fleets read **set per fleet** and have no selector. They are set in
the fleet's definition, under its `decisions` keys: `stop_check`, `wake_check`, `triage`,
`commit_message` and `effort`, each `off`, `shadow` or `on`. There `shadow` is the word for
**Record only**. A worker can override them for itself. See
[Write a fleet definition](fleets/definition.md). The switch on the Steering page still turns all of
them off at once.

## Which model answers

The model you install with the command above is [d1-2B](https://huggingface.co/LiquidAI/d1-2B-GGUF).
Liquid AI made it for questions of this kind and publishes it. The command takes the file
`d1-2B-Q4_K_M.gguf` from there and refuses it when its checksum is not the expected one.

**Licence.** The [LFM Open License v1.0](https://huggingface.co/LiquidAI/d1-2B-GGUF/blob/main/LICENSE)
lets you use the model for any purpose, work included, while you or your company have less than 10 million
US dollars of revenue a year. From 10 million on, it does not cover commercial use. The command says so
before it downloads anything.

**What it does well and badly.** It answers most points in 50 to 250 milliseconds on an NVIDIA RTX 2080
Super. In a test on 26 December 2026 it recognised in 94% of 88 clear cases whether a message corrects
or accepts a turn. It is weak at one thing you will notice: whether a lesson fits what you asked. There it
agreed with a larger model in 67% of 290 cases, and always saying no would have given 70%. You can switch
that point, **Lesson supply floor**, off; see [Set a mode for one point](#set-a-mode-for-one-point).

mike's author runs another model of his own, which is not published. mike's own defaults still name that
one, so the two settings above are needed. To use any other model, start its server yourself and set the
same two settings. They count from the next question.

## Read the Decisions page

The page has three views:

- **Now** covers the last 24 hours, 7 days or 28 days. Each row is a point, and the line under its name
  says why it is in its state.
- **By week** shows the last eight weeks, so you can see whether a point changed.
- **Retired** lists the points mike no longer asks. They count in no figure on the other views.

In **Now**, the first columns follow a question to its result. **Asked** is how often mike asked the
model, **Answered** how often an answer came back, and **Applied** how often mike acted on it. **Took
effect** counts the results that are known to have arrived where they were meant to go; a blank there
means only that nothing was recorded. **Time** is the median, so half of the calls took that long or
less.

Click a point for its own page:

| Tab | What it shows |
|---|---|
| **Overview** | What the point decides, its mode, what would prove an answer, where questions were lost, and times by version and machine |
| **Evidence** | Where the proof, the clues and the matching answers came from, and how many answers have no known outcome |
| **Learning** | How far each question is: the proven cases it has and needs, how each attempt to fit a model on them did, and which model is chosen |
| **Questions** | The exact questions and the answers on offer |
| **Decisions** | The decisions themselves, newest first, each with a page of its own |

For a fleet, you can also open the fleet, click a session and read the **Decisions** group in the
inspector.

**Export** saves the figures of the chosen period as a JSON file. It holds counts,
shares, times and dates, and no text that you, a session or a model wrote: no questions, facts, notes or
error messages. Your machines are numbered, not named. A name that mike does not know to be harmless,
such as a topic, is written as `other`.

### The four states

| State | What it means |
|---|---|
| **Learned** | A model fitted on proven cases has answered at least one of the point's questions in the last 28 days |
| **Rule** | In the last 28 days, a fixed rule settled more cases than the model was asked about |
| **Unresolved** | The usual model answers, and no learned model has answered yet. The line under the name says what is missing |
| **Inactive** | mike is not asking: the point or the feature that uses it is off, no work has reached it, or it was not asked in the last 28 days |

**Unresolved** is not a fault. While the point's mode is **On**, mike acts on its answers.

### What shows that an answer was right

Three columns answer three different questions, and the page never adds them up.

- **Proven right**: did the answer turn out to be right? Something other than a model settled the whole
  question, such as you in a blind check, git, a later step in the session or a fixed rule. The number beside the share
  counts the cases. With fewer than 10 it shows the number right out of the total, such as **3/4**.
- **Clues**: did something later point to right or wrong? A clue leaves room for doubt or settles only the
  easy cases, so clues are counted **for** and **against** and get no percentage.
- **Same answer as**: did another model say the same? mike puts some stored questions to a Claude model
  again and counts how often the answers match. Two models can make the same mistake, so a match is no
  proof. Older records can also name Jev, an outside model that mike used until 26 December 2026.

The second answers send the stored facts of those decisions to Claude. **Second answers per point and
day**, in the **Decisions** section of the settings, limits them (10 unless you change it); 0 asks none. See [Privacy](privacy.md).

### Why a new installation has no proven cases

At first every point shows **0 cases** under **Proven right**, and the page says **No point has a proven
case yet**. This is expected. It means that nothing has settled an answer yet, and says nothing about
whether the answers were wrong.

The column fills from your ordinary work, when something that happens there settles a question. A commit or a
test run in a turn shows that the turn shipped or checked something. A mail that names the message it
answers shows which message it belongs to. Some points need events that are rare, so they can stay at
0 cases for a long time. **Proof needed** on a point's **Overview** tab says what that point waits for.
You can add cases yourself: see [Give an answer of your own](#give-an-answer-of-your-own).

Proven cases are also the only ones that can train and test a learned model. Once a point has enough of
them, mike fits a model, and chooses it only when it passes a test on newer cases. Each machine then
loads it before it answers. To go back to mike's usual answer, take the model out of use on the
**Learning** tab.

### See whether a point is learning

Open the point, then its **Learning** tab. **Progress** has a row for each question:

- **No fit yet**: how many cases the question has and what a first fit needs. If it has none, the page
  says where cases can come from.
- **Too few cases**: how much it has of each thing a fit needs. If there are enough cases for a try-out,
  **Preview** shows how that went. A preview makes no model and answers nothing.
- **Tested**: its newest fits, up to 20, oldest on the left. The two bars of a fit are **Before**, how
  often mike was right without the model, and **After**, how often it is right with it, on the same newer
  cases. A bright bar is the model that is chosen now, a dim one a model that was chosen before, and an
  outlined one a model that was not chosen. **On trial** means that a model did well on past cases and is now tried beside real prompts. Its
  answers are not used yet.

**Learning curve** shows what the model gets right by itself after learning from a quarter, half and all of
its sessions. A model can look good only because one answer is right most of the time. So the grey area shows
the most that anyone would get right by always giving one same answer. The sentence below the curve says
which of these holds:

- **Nothing is learned yet**: the model is not above the grey area.
- **Too close to tell**: it is above, but on fewer than 10 test cases, or by so little that luck alone gives
  such a lead 5 times in 100 or more.
- **This does not show whether anything was learned**: the most that one answer gets is not known. That is
  usual for questions where every case has its own options.
- Only the two counts: the lead is clear.

The line is cyan only for a model with a clear lead. In every other case, and in a preview, it is grey.

A percentage stands only where there are enough cases and all of them settle the whole question. Tests on
hard or partial cases show counts, and don't tell you how good the point is.

Click a fit to see its figures and its curve. Click its date to open it under **Fits**, where every number
is.

## Give an answer of your own

mike learns only from answers that it knows are yours. In a **blind check** you judge a past decision
without seeing what mike answered.

1. On the Decisions page click **Blind checks**. A point's **Evidence** tab has **New blind check**.
2. Choose the Claude Code session you will type in, then the point, and click **Draw a check**.
3. Read the question and the facts. If you already know what mike decided, answer `unsure`.
4. In that session, type one of the lines the page shows, such as `blind check 12: yes`. Type it by
   hand and on its own. A pasted line does not count.

A few seconds after Claude has answered that prompt, the page shows that your answer is stored, or
why it is not. Claude sees the number and your answer. The facts stay on the page.

A check stays open for 7 days, also when you close the page. Once your answer is stored, **Open
decision** shows what mike answered. Until you open it, a different reply cancels yours.

## Mark a mistake

1. Open the point, then its **Decisions** tab. **Wrong** lists the decisions that later evidence
   disagrees with, **Failed** the calls without a usable answer, and **Unlabelled** the answers that nothing
   has checked.
2. Click a decision's time to open it.
3. Click **Mark as a mistake**. If the decision had several questions, choose the one that went wrong.
4. Choose **Right answer** and pick it. If the right answer was not on offer, choose **Wrong answer**, pick
   the one that was wrong, and use the cause **Missing candidate**.
5. Choose a **Cause**. Under **Change made** you can note what you did about it.
6. Click **Save**. Your review stands at the foot of the decision's page, with **Edit** and **Remove**.

The review is kept, and it never trains a model or counts as proof. The page showed you mike's answer
before you gave yours, and seeing an answer first can sway the person who judges it. Saving a review
does not change how mike decides. To stop mike acting on a point's answers, set the point to
**Record only** or **Off**.

## Export the answers

`mike decisions export --out <FILE>` writes the recorded answers, one per line, with the model,
the time, the chances it gave and whether mike used the answer. `--with-outcomes` adds the labels.
Only you can read the file. The state, the questions, the raw reply and a label's evidence are
empty, because they can hold what sessions said.

`--with-text` fills them in. It needs `--out`, and mike refuses to write such a file inside a git
repository. Delete the file once you have used it: mike cannot erase it when you leave a session
out later.

An export leaves out the answers about a session that is gone, or that is left out of evaluation
in whole or for one of its turns. It also leaves out every answer that does not say which session
it is about, such as those about log lines and those loaded with `import-replay`. At the end it
prints how many it left out.

## Replay without overclaiming

Current post-alpha.5 source builds provide `mike decisions replay` to ask today's questions
about historical evidence and compare the answers with labels. It is not an offline dry
run. It calls mike's decision model and sends it the reconstructed context, which holds what
sessions said. So it runs only where that model is served: when `local_answers.url` points to
another machine, it stops before it reads any session. It sends nothing
to a live session and does not establish how one would respond. Switching off live
decisions is not a promise that an explicitly requested CLI replay makes no model calls.

[The replay report in PR #333](https://github.com/temet-ai/mike/pull/333) reports improvements
on the same `claude_review` examples used to investigate the weak points, including 50/50
for text origin. Those are agreement results on that reviewed set, not independent accuracy estimates or proof of live prompt behavior. The report also
notes turn-judge variation between 37/50 and 38/50 on the same code. Keep an untouched
labelled set for a separate evaluation before generalizing an improvement.

Before running a replay, check `mike decisions replay --help` for the installed point names
and options. Choose a bounded `--limit` and, where useful, `--since`; without them the source
implementation considers all available history. `--out` is required and replaces an
existing file. Only you can read the file. Each line has the labels, the answers and a digest
of what was asked, and none of the sessions' words.

`--with-text` adds what was asked, with those words. mike refuses to write such a file inside
a git repository. It also cannot erase it when you leave a session out later, so delete the
file once you have used it.

A replay leaves out every session that is left out of evaluation, or that has a turn that is,
and every session that is gone. The same goes for a stored decision that does not say which
session its text is from. mike checks this when it reads the items and again before each
question. For the points that replay reviewed decisions it prints how many it did not read.

The replay may reconstruct context rather than reproduce the original request exactly:

- Text-origin replay reads the captured request body and recomputes its signals.
- Leaf-judge replay supplements the report with captured command output and test names at
  its commit. `MIKE_REPLAY_REPOS` names a parent directory whose immediate children are
  searched for a repository containing that SHA, not a list of paths or a repository by
  itself. Missing repositories leave that reconstruction without freshly loaded test names.
  The output lookup uses a case-insensitive substring match on the command text within
  the previous 24 hours, in the sessions that the decision was about. Check that the selected
  output really belongs to the reported
  work before treating it as proof; a matching command is not unique provenance.

Read skipped-context counts, failures and any early-stop reason along with the score.
`agrees with current judge` is agreement with an earlier decision, not an independent
correctness label. Preserve the model, question-set version, source ids and reviewed
sample size when comparing runs. These are source-verified limitations, not a replay
performed for this guide or confirmation that an installed release includes the changes.

## What it costs and how it is limited

A call to the local model costs nothing but the time of the machine that runs the model, and the memory of its graphics card while the model is loaded: about 1.6 GB for d1-2B. Background calls go one at a
time, so that a session's question does not wait behind them. `local_answers.model` names the model
and `local_answers.url` says where it listens. The second answers from Claude
are the exception: they use the Claude model that also judges lessons. Settings are listed in
[Settings](settings.md).

## If something looks wrong

| You see | What it means | What to do |
|---|---|---|
| **Decisions are off** | The switch is off | Click **Open settings** and switch on **Enabled** |
| **Never asked** under a point's name | No work has reached the point yet | Nothing to do; it fills when the question comes up |
| **0 cases** under **Proven right** | Nothing has settled an answer yet | Nothing to do; see [Why a new installation has no proven cases](#why-a-new-installation-has-no-proven-cases) |
| Many calls **failed**, **timed out** or **not sent** under **Answered** | The model's server is down, slow or busy | Check that it runs at `local_answers.url`; **Calls without an answer** on the point's **Overview** tab gives the reasons |
| **set per fleet** on a point's page | The mode comes from a fleet definition | Change it in the definition |

Related pages: [The judge](judge.md) for how turns are labelled, [Steering](steering.md) for the
notes a session gets, and [Fleets](fleets/README.md).
