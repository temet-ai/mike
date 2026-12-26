## Where to find it

Click **Decisions** in the left navigation (Insight group). [The page](/decisions) lists every decision point. Each point has its own page, where you can open any single decision.

The master switch and the model's settings are in **Settings**, **Steering**, in the **Decisions** section. For a single session, open the session, open **Session controls**, then **Steering activity**, and open the **Intervention timeline**. For a fleet seat, open the fleet, click the seat, and read the **Decisions** group in the inspector.

## What a decision point is

At many places mike has to answer a small question before it acts: is this nudge worth sending, does this message correct the previous turn, does this mail need to wake the seat now. A decision point is one of those places. A small model of mike's own answers most of these questions, a rule in code settles some of them, and code decides what to do with the answer. The model never writes the nudge or takes the action itself.

mike records every call to the model, with the question, the answer, and how long it took. When the model cannot be reached, is busy or takes too long, a point that a session waits for acts as it would with decisions off, and background work waits and tries again later. A failed call never blocks a session.

## The three views

- **Now** shows what each point did in the last 24 hours, 7 days or 28 days: how often it was asked, how long an answer took, and what shows that the answers were right. The line under each name says why the point is in its state.
- **By week** shows the last eight weeks, so you can see whether a point changed. **Labels by** switches between Claude's answers and later events. When more than one model has answered at a point, each has its own line.
- **Retired** lists the points mike no longer asks, with what their records are still good for. They count in no figure on the other views.

**Export** saves the figures of the chosen window as one JSON file. It holds counts, shares, times and dates, and no text that you, a session or a model wrote. Machines are numbered, not named. On a point's page it saves that point in detail.

## What shows that an answer was right

The page keeps three kinds of evidence apart, because they do not say the same thing.

- **Proven right**: something other than a model settled the whole question, such as you in a blind check, git, a later step in the session or a fixed rule. The cell shows the share that was right and the number of cases. Under 10 cases it shows the number right out of the total, such as **3/4**. **0 cases** means that nothing has proved or disproved an answer yet. It does not mean that the answers were wrong.
- **Clues**: something that happened later points to right or wrong and leaves room for doubt, or settles only the easy cases. Clues are counted **for** and **against**, and never turned into a percentage. A sign from you can be a clue too, when it does not settle the whole question.
- **Same answer as**: Claude, or Jev, answered the same question, and this is how often the answers matched. Two models can make the same mistake, so a match proves nothing. Jev is an outside model that mike used until 26 December 2026.

Only proven cases can train and test a learned model. A model that did well enough is first **chosen**, then loaded by each machine, and then it answers. The **Learning** tab shows these steps apart. You can take a chosen model out of use there. mike then goes back to its usual answer, and the model and its figures are kept.

**Progress**, at the top of the **Learning** tab, shows how far each question is.

- With too few cases, it shows how much there is of what a fit needs. A **preview** learns from the cases there are, to see whether there is anything to learn. It makes no model.
- **Over time** has two bars for each fit: how often mike was right without the fitted model and with it, on the same newer cases. A bright bar is the model that is chosen now, a dim bar one that was chosen before, and an outlined bar one that was not chosen. **On trial** means that a model did well on past cases and is now tried beside real prompts. Its answers are not used yet.
- **Learning curve** shows the model by itself, after learning from a quarter, half and all of its sessions. The grey area is the most that always giving one same answer gets right. The sentence below says whether the model is clearly above it, too close to tell, or not above it. Without a figure for the grey area, nothing shows whether anything was learned. The line is cyan only for a model that is clearly above.
- Tests on hard or partial cases show counts and no percentage, because they do not say how good the point is.

The **Evidence** tab of a point shows where each kind came from, and how many answers have no known outcome.

## The four states

- **Learned**: a model fitted on proven cases has answered at least one of the point's questions in the last 28 days.
- **Rule**: a rule in code settled more cases in the last 28 days than the model was asked about. This does not change with the window you choose.
- **Unresolved**: the usual model answers. The line under the name says what is missing: a first proven case, more cases, a fitted model that did well enough, or the first answer of one that is chosen already.
- **Inactive**: mike is not asking. The point or the feature that asks it is off, no work has reached it, or it was not asked in the last 28 days.

An unresolved point still works: while its mode is On, mike acts on its answers.

## Reading time and volume

- **Asked** is how often mike asked the model. Under it stands how often it could have asked, and how many times it skipped the question or a rule settled it. Where mike does not count this yet, those lines are missing.
- **Answered** is how often an answer came back. The rest **timed out**, **failed**, or were **not sent** because the model was busy or a limit was reached.
- **Applied** is how often mike acted on the answer. An answer can be right and change nothing, so this is normally lower than Answered.
- **Took effect** is how often a receipt shows that the result arrived where it was meant to go. A blank cell means that no receipt was recorded, so nothing is known about arrival.
- **Time** shows the median: half of the calls took this long or less. The **95%** line under it is the time that 95 of 100 calls stayed within. Both cover only the model that answers now, and include calls that timed out or failed. **in all** runs from the moment the question came up until the answer was used.

On a point's page, **From due to used** shows the same steps one under the other, with the reasons for each loss. **Time by version** and **Time by machine** show where slow calls come from.

## Modes

Each decision point has its own mode. Open the point and use the **Mode** selector on its **Overview** tab.

- **On**: mike acts on the answer.
- **Record only**: mike asks and stores the answer, and does nothing with it. Use it to watch a point before you trust it.
- **Off**: mike does not ask.

In the list, **record only** or **off** stands after the name; a point that shows neither is on. The five fleet points take their mode from the fleet's definition, so their page shows **set per fleet** and no selector.

The **Enabled** switch in the Decisions section of the settings turns the whole layer on or off. It applies to the next decision with no restart. With the switch off, no point calls the model, whatever its own mode says, and the page shows **Decisions are off**.

The model runs on a server of yours at the address in **Address of the local model**, and needs no key.

## Blind checks

mike learns only from answers that it knows are yours. A blind check is how you give one: you judge a past decision without seeing what mike answered.

1. Click **Blind checks** on the Decisions page, or **New blind check** on a point's **Evidence** tab.
2. Choose the Claude Code session you will type in, then the point, and click **Draw a check**.
3. Read the question and the facts. If you already know what mike decided, answer `unsure`.
4. In that session, type one of the lines the page shows, such as `blind check 12: yes`. Type it by hand and on its own. A pasted line does not count.

A few seconds after Claude has answered that prompt, the page shows that your answer is stored, or why it is not. Claude sees the number and your answer. The facts stay on the page.

A check stays open for 7 days, also when you close the page. Once your answer is stored, **Open decision** shows what mike answered. Until you open it, a different reply cancels yours.

## Marking a mistake

1. Open the point, then its **Decisions** tab. **Wrong** lists the decisions that later evidence disagrees with, and the Evidence column says whose. A different answer from Jev alone does not put a decision there. **Failed** lists the calls without a usable answer, and **Unlabelled** the answers that nothing has checked.
2. Open a decision. It shows the facts mike gave the model, the answers on offer, what the model answered, what mike did with it, and what came later.
3. Click **Mark as a mistake**. Choose **Right answer** and pick it, or choose **Wrong answer** and pick the one that was wrong. If the right answer was not on offer, use **Wrong answer** with the cause **Missing candidate**.
4. Choose a cause. Under **Change made** you can note the issue or commit that fixes it. Click **Save**.

Your review is kept with the decision, and you can edit or remove it later. It never trains a model and counts in no figure on the page, because you saw mike's answer before you gave yours. Saving it does not change how mike decides: that takes a change to the point itself. Once newer answers to the same question have been proven right or wrong, it shows how many were right.

## Steerer nudges

When a steerer's nudge was later labelled, its row in the intervention timeline says **sent right** or **sent wrong**.
