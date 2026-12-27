# Would a cross encoder pick better lessons?

This compares two ways to order the lessons of a request, on the same lessons:

- `prompt_match`, the cosine between the request and the lesson from Mike's embedding model. It is the first input of Mike's lesson selection.
- a cross encoder, which reads the request and one lesson together. It is Mike's own local reranker, bge-reranker-v2-m3.

It reads the capture database as `mike_adhoc`, which can only select, and calls two model servers on this machine. It writes nothing and cannot activate a model. The output holds counts, scores and digests, without words or ids.

From the repository root, on the capture host, with Python 3.12 or newer:

```sh
python3 -B scripts/decisions/lesson_pairs --check
python3 -B scripts/decisions/lesson_pairs
python3 -B scripts/decisions/lesson_pairs --if-supported --unless "$LAST_EVIDENCE_DIGEST"
cd scripts/decisions && python3 -B -m unittest test_lesson_pairs
```

`--check` reports the support and wakes no model.

## On a schedule

Use the last command and give it the `evidence_digest` of the last report. It scores only when there is something new and enough of it:

- `--unless` stops when the compared evidence and the trainer's policy are the same as in that report. A new case that is left out is not new evidence. It does not notice a new model file: leave it out after you change one.
- `--if-supported` reports the support, without scoring, until the held-out part has all it needs.

The models are shared with live decisions. Calls go one at a time, and each waits as long as the last one took, up to a second. A run ends as `postponed` when a live prompt got its lessons late in the last two minutes: over 500 ms on the server, or over 600 ms at the client where one reports. It looks before the first call and every ten seconds. `--seconds` (120) limits the scoring. Stop the process if it is still there 90 seconds after that.

| `state` | Exit | Meaning |
|---|---|---|
| `compared` | 0 | Both orderings were scored. Read `verdict` and `still_needed`. |
| `checked`, `unchanged` | 0 | Nothing was scored. |
| `postponed` | 2 | Live prompts were late. Keep the old digest and try again later. |
| `unavailable` | 2 | `reason` says what is missing: the database, a model server, time, or stable evidence. |

`verdict` is `insufficient` until the held-out part meets the policy of the lesson trainer's latest run, for each answer among the supplied lessons and among the withheld ones. After that it is `challenger_better`, `challenger_worse` or `no_difference_shown`. Better needs an interval above zero, the policy's smallest gain, no loss on either the supplied or the withheld lessons, and no loss at the same number of lessons sent.

## What is compared

- **The answer** is whether the lesson applied to the work, from receipts of the session's own tool calls (`lesson_receipt`, `lesson_past_hold`, `lesson_kept_back`). What a reviewing session thought is not an answer here.
- **The words** are the ones in the recorded decision that sent or withheld the lesson: its request, its lessons, and nothing later. A supplied lesson that names no decision needs exactly one that sent the same words to that session in the two minutes before.
- **Left out**, with a reason: withdrawn, reserved, excluded or conflicting evidence, a receipt that no longer says the same, and a decision or text that is missing or cut. `left_out` counts them by answer, so a lopsided loss shows.
- **Unsettled lessons** are ranked with the others and counted as `unknown`. They are never a no.

The newest seven days are held out. Development keeps only session families that are not held out, and answers that were known before that week. It has one use: to choose between the 600 characters of a request that Mike's client sends today (`cross_encoder`) and the whole recorded request with what came before it (`cross_encoder_whole`). With fewer than five of either answer it uses the first.

## Reading the numbers

- `separation` is the chance that a lesson that applied scores above one that did not. One half is chance. Supplied and withheld lessons are never paired, because a supplied lesson can have caused the work that shows it applied.
- `withheld` has the rare cases: a lesson that applied there is one Mike missed. `wrong_time` has the hard ones: the decision found the lesson to be about the work, and it did not apply.
- `same_number_of_lessons` lets each ordering send as many lessons as the decision did, in requests where some were sent and some were not. `recorded_decision` is what Mike did send.
- `against_the_score_mike_recorded` uses the score a lesson was sent with, which also counts shared words and how often the lesson was used. Only sent lessons have one.
- `rebuilt_baseline` shows how far `prompt_match` is from the value the trainer stored for the same case.
- Intervals draw whole session families again, 2,000 times.

All these lessons had already passed Mike's own prompt match to be asked about, which leaves `prompt_match` less to separate. Only lessons whose text names something a tool call can show have an answer, so the result does not stand for every lesson.

## Another scorer

```python
from lesson_pairs import compare, scorers

budget = scorers.Budget(120, scorers.live_prompts_are_late)
report = compare.run(scorers.PromptMatch(budget), [my_scorer])
```

A scorer has a `name`, a `model` to report, a list `seconds` of call times, and `score(task, texts, before)`, which returns one number per lesson, higher for a better fit. It gets private words, so it must stay on this machine.
