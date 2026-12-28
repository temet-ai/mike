# Record what a session saw, and count it by any question

`scripts/decisions/observe` lets a Claude or Codex session note what a finished turn shows, and count those notes later. Write a new question, name your own facts and group by them without changing Mike.

It needs Python 3.11 or newer. It reads the capture database as the role `mike_adhoc`, which can only select, with a limit of 5 seconds a query. It writes only through mike's API, to the notebook of the session that observed.

## Look at decisions and record what they show

```sh
scripts/decisions/observe points
scripts/decisions/observe queue lesson_supply --limit 20
scripts/decisions/observe queue lesson_supply --kept-back
scripts/decisions/observe queue turn_judge --axis reaction
scripts/decisions/observe context 138584 --text
scripts/decisions/observe check draft.json
scripts/decisions/observe record draft.json
```

- `points` includes every registered decision point. Zero items means no eligible live question in the period. Older training examples may still exist.
- `queue` lists decisions that neither evidence nor sessions have settled, in a random order that `--seed` fixes. Each line has the item, its allowed targets and the turns to cite. It never shows what mike answered.
- An observed decision leaves the queue once mike accepts its notes and they all give the same target. Abstentions, contradictions and refused notes leave it open. A mike without `decisions.session_observations` leaves every observed decision in the queue, so use another `--seed` to get different ones.
- For `lesson_audience`, cite only the turn that supplied the lesson. Mike checks the session, the original wording and the revision. If the source cannot be verified the item stays out of the queue. Context shows that lesson alone, even when the call decided several audiences.
- Where `paired_item_id` is present, read both items together. Answer the topic and the actual occasion separately. A relevant lesson can still be premature.
- `--kept-back` shows only lessons that did not go out, so you know what mike did with them. Leave it off when that could sway you.
- `--unlinked` adds decisions with no recorded turn and cites the first turn after them.
- `context` shows one decision with the turns around it. For `session_judge` it includes the whole preceding conversation in order, with operator messages and replies at stops. The text limit applies only to the saved state for this point. Private text is printed only with `--text`. Do not copy it into a note.
- `turns SESSION` lists turns to cite when no decision matches your question.
- `check` writes nothing. It exits with 1 when an observation is refused.
- `record` runs the same check, then writes the note. Running it again adds only what is missing. `--keep-the-rest` leaves out refused observations and records the others.
- `withdraw NOTE` cancels one of your own notes.

A session writes only in its own notebook. Mike looks up `CODEX_THREAD_ID` first, then `CLAUDE_CODE_SESSION_ID`. `record` and `withdraw` refuse any other `--session`. Pass your own UUID there only when neither variable identifies you. `check --session` and `queue --author` take any session, since they write nothing.

## Draw a sample over all questions

```sh
scripts/decisions/observe audit
scripts/decisions/observe sample --limit 20 --seed 1
scripts/decisions/observe sample turn_judge lesson_supply --focus answers_differ,close_call --random 0
scripts/decisions/observe audit --sample all
scripts/decisions/observe stats --by draw.part,draw.reason,target
```

`sample` reads every open decision your session may cite, over all points or the ones you name, and prints some of them in the shape of `queue`. It takes about four seconds. Review them as usual, and copy `facts.sample_draw` from the line into the `facts` of your observation. `check` refuses a `sample_draw` that belongs to another decision.

By default it also compares the newest saved models with what mike did, which adds about three seconds. See [below](#find-where-a-new-model-would-change-something).

A sample has two parts, mixed in one order.

- The random part gives every decision in the frame the same chance. `--random` sets its size, a quarter of `--limit` by default. A random draw that a session has already reviewed stays in the sample and is not shown again, so earlier reviews do not skew it.
- The focus part takes turns between the reasons below. Within a reason, the question with the fewest picks so far goes first. `--per-session` limits how many come from one session, 3 by default.

| Reason | What it means |
|---|---|
| `candidate_differs` | The newest saved model is sure enough to decide and would do something else than mike did. It takes the first turn in each round |
| `answers_differ` | Two recorded predictions for the same decision differ, both among the offered answers. They come from the calls of the decision and from a Claude model's later second answer. Few decisions have a second prediction |
| `close_call` | The two highest recorded shares lie less than 0.2 apart. These are the shares the model gave, not a measured chance of being right. A decision without recorded shares is never a close call |
| `call_failed` | A call timed out, broke the format or left this question out |
| `answer_mix` | Draws each recorded answer of a question equally often, so that rare answers are seen. It cannot tell you which answer was recorded |
| `few_examples` | Prefers the questions with the fewest training examples, whatever the decision |

No line says which part or reason it came from, because knowing it could sway you. `sample_draw` holds that, sealed for the one decision. It is no secret, so do not open it before you have recorded your reading. After that, `stats` and `rows` read it as `draw.part`, `draw.reason`, `draw.sample`, `draw.chance` and one true or false for each reason, such as `draw.close_call`.

The frame holds decisions that Mike asked a model about, that evidence has not settled, that a session can cite and that are not kept for tests or for a blind check. The same question about the same thing counts once. A sample therefore says nothing about how often Mike is right overall, and a session's reading still only trains.

- A decision that any session has reviewed is left out, also when the reviewer could not tell. `--again abstained` and `--again conflicting` bring those back.
- The sample ID depends on the seed, options, eligible decisions, their reviews and the draw itself. A change in which decisions the candidate would make differently gets a new ID, even with the same seed.
- `sample` logs the draw as a note of kind `decision_sample` in your own notebook, once for each sample. It holds the seed, the options, the size of the frame and every draw. It is not evidence, and the collector does not read it. `--no-log` writes nothing.
- `--unlinked` works as for `queue`. `thread_pick` needs it.
- A point that cannot be read is named on standard error and under `not_read`. If you asked for that point, nothing is drawn.

`audit` prints one line a question. `live_in_all_projects` counts live decisions everywhere. `training_examples` counts those of every source and project. The other columns count only what your session may cite. A question with live decisions and nothing open is a gap that reviewing cannot fill.

`audit --sample ID` shows what came of a logged sample by part and reason: labelled, abstained, conflicting and not reviewed. `all` shows each of them.

## Find where a new model would change something

```sh
scripts/decisions/observe candidates
scripts/decisions/observe candidates turn_judge --axis check_happened
```

A saved model can only gain or lose where it would act differently from mike. `candidates` finds those decisions among the live ones that have no measured outcome yet. It prints one line for each question with a saved yes/no model, and writes nothing.

| Count | What it means |
|---|---|
| `confident_agreement` | The model is sure enough to decide, and mike did the same |
| `differs` | The model is sure enough to decide, and mike did something else |
| `abstains` | The model is not sure enough. Mike's answer would stand |
| `no_inputs` | Mike recorded no inputs that this model can read, often because the inputs changed since |
| `no_live_answer` | Nothing shows what mike did |

The five counts add up to `unmeasured`.

- `families` counts pieces of work, where a session and those continued from it are one. `with_confident_agreement` counts the families with at least one confident agreement. A decision the model abstains on never adds to it.
- `agreement_cannot_hide_a_forbidden_mistake` leaves out agreements on an answer that the question's policy never allows to be wrong. Those still need their outcome.
- `differs_in_your_project` counts the differing decisions your session may record a reading of. The others need a session of their own project. `projects_with_a_difference` says how many projects hold them.
- `review` suggests a sample over the same period and allows several differences from one session. It adds `--all-projects` when none are in your project. A reading still belongs in the project that holds the turn. The sample mixes in random draws and hides the reason for each selection. Prior reviews, missing citations and the sample limit can leave some differences out.
- The line never says which way the model differs, because that could sway your reading.

An agreement is no proof that either answer is right. These counts change no gate, threshold or model, and mike does not read them. Your reading of a differing decision trains like any other and never tests. To settle one for a test, look for a record of what happened, or ask for a [blind check](../README.md#blind-checks).

The scores come from the [offline comparison](../challengers/README.md), which needs NumPy. Mike rechecks the training, calibration and test evidence and reproduces the saved test score before reporting a count. The decisions come from mike's own population query, over at most the last 7 days and never from before the test week of the run. What mike did is the value it applied, which can differ from the answer the model gave.

A question is left out, with the reason under `not_compared`, when:

- a learned model already answers it, or mike applies its answers only as a whole call
- evidence the model learned from was withdrawn, or its saved score does not come back
- mike has given no live answer since the test week began
- mike applied something else than a live answer it was sure of

`sample` then draws for its other reasons. It fails only when `candidate_differs` is the one reason you asked for. A sample logs the runs it compared as `candidate_runs`.

## The file

```json
{"version": 1,
 "question": "Did the kept-back lesson fit the task?",
 "observations": [
   {"item_id": 123, "turn_id": 456, "basis": "prompt", "target": "true",
    "reason": "The task is the kind of change the lesson is about",
    "facts": {"situation": "release work", "tries": 2}}]}
```

- `item_id` is a decision item. Leave it out for a research observation that belongs to no decision.
- `turn_id` is the exact turn that shows the answer. `basis` is `prompt` for what the operator typed and `closing` for the final reply.
- `target` is one of the item's targets as text, or `null` when the turn does not settle it.
- `reason` is a short paraphrase, up to 512 characters.
- `facts` are your own dimensions: text, numbers, true or false.

One observation a line also works, with `--question`. A long list is split into notes of 100.

`check` refuses text with e-mail or web addresses, home paths, UUIDs, phone numbers, keys or @names. It also refuses seven words in a row taken from the prompt or the final reply of a cited turn, in the question, a target of your own, the reason or a fact. It cannot recognise a person's name, so leave names out yourself.

## What an observation is used for

| Use | Meaning |
|---|---|
| `label` | The citation holds. It may train a model, never test one |
| `comparison` | It holds, but stronger evidence exists, the session is kept for tests, or mike kept no inputs |
| `abstains` | `target` is `null` |
| `research` | It names no decision |
| `conflicting` | Another note gives the same decision a different target |
| `refused` | The turn, target or decision does not hold up. The reason is printed |

A session's reading can be wrong. mike decides again in `decisions.session_observations`, and `accepted` in `rows` shows what it let through. `accepted` is `null` on a mike without that view. Decisions with no session, such as those of `change_author`, cannot be cited yet.

For a reaction or finding of fault, cite only the next operator prompt and only if Mike can link it to a single turn. A later prompt about something else cannot establish a reaction.

`collected` marks the observation Mike used for a current training example. Several sessions may agree, but only one contributes the example. `fitted` means the shared trainer used that example in a run that produced a model. `last_fit` identifies the most recent such run. The specialist lesson selector has its own record. These fields do not show whether a model answers live calls.

## Count

```sh
scripts/decisions/observe questions
scripts/decisions/observe stats --by point,axis,accepted,collected,fitted
scripts/decisions/observe stats --by point,fact.situation,target
scripts/decisions/observe stats --by fact.situation --where point=lesson_supply --where 'fact.tries>1'
scripts/decisions/observe rows --where use=conflicting
```

Conditions take `=`, `!=`, `<`, `<=`, `>`, `>=` and `~` for "contains". `proof` in `stats` counts how often observations agree with stronger evidence.

## Tests

```sh
cd scripts/decisions && python3 -B -m unittest test_observe test_observe_sample test_observe_candidates
```

They use a stand-in for the database and for mike. `MIKE_OBSERVE_PSQL` replaces the `psql` command and `MIKE_INSPECT_URL` the API address.

The database test checks the source turn of a lesson, a later turn in the same session and changes that invalidate an earlier reading. From the repository root, run it against a fresh, disposable clone of the migrated test database named `claude_proxy_test_aud_` followed by twelve lowercase hexadecimal digits. It rolls back its fixtures.

```sh
psql -X -v ON_ERROR_STOP=1 -d "$TEST_CLONE" -f scripts/decisions/test_audience.sql
```
