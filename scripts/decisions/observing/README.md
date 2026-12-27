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
cd scripts/decisions && python3 -B -m unittest test_observe
```

They use a stand-in for the database and for mike. `MIKE_OBSERVE_PSQL` replaces the `psql` command and `MIKE_INSPECT_URL` the API address.

The database test checks the source turn of a lesson, a later turn in the same session and changes that invalidate an earlier reading. From the repository root, run it against a fresh, disposable clone of the migrated test database named `claude_proxy_test_aud_` followed by twelve lowercase hexadecimal digits. It rolls back its fixtures.

```sh
psql -X -v ON_ERROR_STOP=1 -d "$TEST_CLONE" -f scripts/decisions/test_audience.sql
```
