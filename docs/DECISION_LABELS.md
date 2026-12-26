---
title: Where the labels of each decision point come from
status: active
created: 2026-12-25
updated: 2026-12-26
summary: One row per decision point - its label sources, how many labels a week each gives, who writes them, and what each may be used for.
---

# Where the labels of each decision point come from

A label says whether one decision was right. It is a row in `decisions.outcomes`. [Section 18b of `ARCHITECTURE.md`](ARCHITECTURE.md#decision-points-where-each-outcome-comes-from) says how each source works its label out. This page says who writes it and what it may be used for.

## Who writes a label

`decisions.outcomes.writer` holds one of these. An insert that leaves it out gets the writer of its source from `decisions.label_writers`, or `silence` when the label is the one that source gives after waiting (`silent_label` there).

| Writer | Meaning |
|---|---|
| `operator` | Dawid did or said something that settles it |
| `git` | A push or a commit settles it |
| `session` | What a session did later settles it |
| `code` | A rule in code settles it from the stored facts |
| `claude` | A Claude model judged it |
| `jev` | Jev, the outside model that answered the points until 26 December 2026, wrote it, at this point or at another |
| `silence` | Nobody gave it: nothing happened in the days the source waits |
| `mixed` | A row from before 25 Dec 2026 that was drawn from verdicts of several writers |
| `our_model` | mike's own decision model wrote it: it was drawn from a supply verdict the model gave. No right-rate counts it, because the model would be right for saying so itself |
| `unknown` | Its source has no row in `decisions.label_writers` |

A decision can have several labels. Where one is wanted, the operator's own label counts first, whenever it was written. After it come git, sessions and code, then Claude, then Jev, then silence, then mike's own model, and the newest within each (`writer_rank` in the view).

A source says nothing about a point as a whole when it can only say right, can only say wrong, or labels only calls that are harder or easier than the rest. `whole_point` is false for it, and the right-rates and label counts leave it out. These are the six:

| Source | Point | Why it is left out |
|---|---|---|
| `message_anchor` | `prod_detect` | It labels only the messages whose text settles the answer, which are the easy ones |
| `thread_kept_moving` | `thread_status` | It can only say wrong |
| `committed_soon_after` | `change_author` | It labels only the answers that named a session, and only where one of the sessions in question committed the file |
| `lesson_operator_verdict` | `lesson_shape`, `topic_assign` | Archiving a lesson can only say wrong. Right comes from seven days of silence |
| `operator_merge` | `project_merge` | Merging can only say right. Wrong comes from fourteen days of silence |
| `sonnet_rejudge` | `turn_judge` | It labels only the turns the decision model was unsure about. The decisions page shows it on a line of its own |

Labels drawn from supply verdicts carry the writer of those verdicts. They count as our own model's as soon as one of them is, else as Jev's as soon as one is Jev's.

This query selects a point's labels without the ones Jev or our own model wrote. Retired sources are left out of the view.

```sql
SELECT * FROM decisions.labels WHERE point = 'lesson_supply' AND not_by_jev AND whole_point;
```

**Do not train a model on the answers of another model.** That rules out labels written by `claude`, `jev`, `our_model` and `mixed`.

- Only labels from Dawid's messages and from events (`operator`, `git`, `session`, `code`) show whether an answer is right.
- Labels written by Claude measure agreement with Claude, and may choose between two wordings of a question where a point has no others. A figure measured on them says so, and stands beside what always giving the commonest answer would score.
- Jev's labels are for comparison.

The decisions page shows in each opened row how many labels each writer gave in a week, our own model's too.

## Who writes them, and when

The `decision_labels` worker (`crates/mike-lessons/src/decision_labels/`) runs every hour on one machine, whether or not the decisions loop is on.

- It runs the label syncs (`crates/mike-base/src/llm/decisions/outcome_sync.rs`).
- It asks for **second answers**: a Claude model (`judge_lessons.model`, `claude/sonnet`) answers the stored questions of a random call from the same stored facts, and its answer is the label the decision model is scored on. The source is `second_answer`. At `turn_judge` the evidence also names the `reaction` and the `delivery` its answers add up to. `decision_labels.second_judge_per_day` sets how many a day each point gets. The default is 10, so 70 a week. On Dawid's machines it is 24 since 26 December 2026, so 168 a week. 24 is the most, because the worker asks one an hour at each point.

### Second answers on request

`mike second-answers` asks for a number of second answers at once, when a point needs labels sooner than the worker gives them.

```sh
mike second-answers --count 50                                # says how many calls it would ask about
mike second-answers --count 50 --execute                      # 50 at each of the worker's points
mike second-answers --count 50 --point semantic_tag --from 2026-12-19T00:00:00Z --execute
```

- It draws, asks and stores with the worker's own code (`second_judge.rs`), so its labels are the worker's: source `second_answer`, writer `claude`, and counted in the right-rates in the same way. Their evidence also holds `"on_request": true`. The worker leaves those out when it counts what it asked today, so the command does not use up `decision_labels.second_judge_per_day`, and that limit does not hold for the command.
- `--count` is the number of answers to store at each point, up to 1,000. A call that has a second answer is never drawn. A call that was left undecided is not asked about, and it and a call whose answer failed are replaced by another. When the window holds too few calls, the command stores what there is and says so.
- `--from` sets where the window starts. Without it, the window is the last 24 hours, as for the worker.
- The model is `judge_lessons.model`, which must be a Claude model. Three calls run at a time. They count as the judge's calls in mike's own call limits. When a minute's calls are used up, the command waits and goes on.
- It stops at the first refusal, such as Claude's usage limit, and after nine failed calls in a row. What it stored until then stays. The end of the output says for each point how many were stored, left undecided and failed.
- The worker and the command can run at the same time, also on two machines. Each takes a database lock on a call before it asks about it (`claim.rs`), so no call is asked about twice.

A lesson that was held and went out anyway is judged by the Claude model (`judge_lessons.model`) and never by the model that held it. While Claude is busy the lesson waits for a later pass. At `supply_verdict` the labels are the operator's own checks (`hand_verdict`). Until 26 December 2026 a Claude model also judged 25% of the lessons mike chose and every lesson that went out although it was held (`second_answer`).

A session that a program drives (one of mike's jobs, an ask-kit question, a script, or a test in a scratch folder) says nothing about how Dawid works (#1088). The second judge draws none of its decisions. The labels of the points that read what the operator said and did (`turn_judge`, `correction_classifier`, `session_judge`, `directive`, `prod_detect`) count in no score there; the view `decisions.labels` leaves them out. Labels of other points stay, such as whether a lesson fitted.

## The points

"A week" is the number of labels, from the weeks of 24 November and 1 December 2026, the last two full weeks of labelling before it stopped on 8 December. For second answers it is what the setting allows by default.

| Point | Label source | A week | Writer | State |
|---|---|---|---|---|
| `turn_judge` | `operator_gold_axes` | 0 | operator | current; needs the operator to label turns |
| | `second_answer` | 70 | claude | current; compared on the reaction and the delivery the answers add up to |
| | `sonnet_rejudge` | not known yet | claude | current (#710); only the turns the model was unsure about, so it is left out of the right-rate and label counts and shown on its own per week |
| | `operator_label` | - | operator | retired: scored below chance (#305) |
| `correction_classifier` | `second_answer` | 70 | claude | current; compared on the kind mike decided. A message it left undecided is not asked again |
| | `operator_kind` | 0 | operator | current; only when the operator sets an ask's kind |
| `session_judge` | `session_shipped` | 124 | git | current, but Jev has not been asked since 5 Dec |
| | `operator_turn_mix` | 0 | operator | current |
| `lesson_supply` | `sent_lesson_verdict` | 6 | the supply verdicts | current; counted only lessons sent by the proxy until 25 Dec, now every route |
| | `held_lesson_verdict` | 264 | the supply verdicts | current |
| `thread_pick` | `supplied_card_verdict` | 78 | the supply verdicts | current |
| `recall_topic` | `recalled_lesson_verdict` | 0 | the supply verdicts | current |
| `lesson_shape` | `lesson_operator_verdict` | 1 | operator or silence | current; left out of the right-rate. A lesson nobody archived counts as right after a week |
| `topic_assign` | `lesson_operator_verdict` | 55 | operator or silence | current; left out of the right-rate. A lesson nobody archived counts as right after a week |
| `lesson_relation` | `second_answer` | 70 | claude | current |
| | `operator_relation_decision` | 0 | operator | current |
| `lesson_relate` | `second_answer` | 70 | claude | current |
| | `placement_review` | 0 | operator | current |
| `lesson_audience` | none | - | - | about 100 calls a week; its answers are not applied yet |
| `topic_merge` | none | - | - | about 145 calls a week; no table records whether a merge was right |
| `semantic_tag` | `second_answer` | 70 | claude | current |
| `supply_verdict` | `second_answer` | - | claude | no longer written since 26 Dec 2026; it was 25% of the lessons mike chose |
| | `hand_verdict` | 0 | operator | current; only when the operator checks an item |
| `search_grade` | `search_result_used` | 27 | session | current |
| | `search_used_reference` | 17 | session | current |
| `repeats_group` | none | - | - | about 210 calls a week; nothing later shows whether two asks were the same |
| `skill_trigger` | `expected_trigger` | 256 | claude | current; the model that drafts a skill writes the expected answer |
| `proposal_order` | `operator_proposal_decision` | 0 | operator | current |
| `label_prelabel` | `operator_gold_label` | 1 | operator | current |
| `probe_session` | `later_operator_turns` | 204 | session | current; whether the operator wrote in the session again. It seldom shows a probe |
| `directive` | none | - | - | 4 calls in the last week |
| | `next_turn_reaction` | - | mixed | retired: scored below chance (#305) |
| `prod_detect` | `message_anchor` | 329 | code | current; left out of the right-rate, because it labels only the messages whose text settles it |
| | `second_answer` | 70 | claude | current; also covers the short messages the rule leaves open |
| | `next_turn_reaction` | - | mixed | retired: scored below chance (#305) |
| `diagnostic_phrase` | `second_answer` | 70 | claude | current |
| | `next_turn_reaction` | - | mixed | retired: scored below chance (#305) |
| `weasel_after` | `jev_after_stream` | - | jev | retired and no longer written: Jev labelled its own answer. Not asked since 15 Nov |
| `gate_blame` | `next_gate_pass` | 0 | session | current; asked only while a fleet's gate fails |
| `code_finding_keep` | none | - | - | about 2 calls a week |
| `change_author` | `second_answer` | 70 | claude | current |
| | `committed_soon_after` | about 90 | git | current; left out of the right-rate, because it labels only answers that named a session |
| | `next_commit_author` | - | git | retired and no longer written: scored below chance (#305) |
| `blocked_dialog` | none | - | - | about 20 calls a week; no later event confirms the dialog's name |
| `needs_operator` | none | - | - | not asked since 27 Nov; `workspace.questions` cannot tell who answered |
| `problem_solver` | `problem_after_24h` | 7 | session | current; asked only while a fleet runs |
| `leaf_judge` | `task_after_pass` | 18 | session | current; asked only while a fleet runs |
| | `acceptance_verdict` | 0 | session | current |
| `mail_reply_link` | `asker_followed_up` | 30 | session | current |
| `project_merge` | `operator_merge` | 3 | operator or silence | current; left out of the right-rate. A pair nobody merged counts as wrong after two weeks |
| `thread_status` | `operator_status_change` | 3 | session or silence | current; left out of the right-rate. A thread nobody closed counts as wrong after two weeks |
| | `thread_kept_moving` | 3 | session | current; left out of the right-rate, because it can only say wrong |
| `docs_agent` | none | - | - | not asked since 14 Nov |
| `log_group` | none | - | - | not asked since 8 Dec, when Wright was switched off. Add it to the second answers when Wright is on again |
| `fleet_stop_check` | `next_task_state` | 13 | session | current; asked only while a fleet runs |
| | `next_stop_facts` | 1 | session | current |
| `fleet_wake_check` | `woken_seat_acted` | 0 | session | current; woken seats only |
| `fleet_triage` | `next_check_same_tree` | 0 | code | current; `retry` answers only |
| `fleet_commit_message` | none | - | - | asked only while a fleet runs; it warns and never refuses |
| `fleet_effort` | none | - | - | asked only while a fleet runs; it labels requests for a report |

Every point also has up to 50 `claude_review` labels from a one-time check on 14 to 16 November 2026. They measure agreement with Claude.

## The model on one question of the turn judge

`qwen3-4b-decisions-2` can answer one of the turn judge's questions a second time, with the prompt it was tuned on: was the turn corrected. That needs a server that takes `/v1/chat/completions`; since 26 December 2026 it is off on Dawid's machines (see [below](#how-our-own-model-is-asked)). With `local_answers.decides` on, the verdict takes that answer, and the turn judge's other answers settle the rest: accepted or redirected, and what was delivered. With it off, the answers are only compared with the turn judge's.

The turn judge's own answers decide that part as well whenever the model has not answered within ten seconds, cannot be reached, or failed twice in a row less than a minute ago (the wait doubles up to ten minutes). `memory.turn_verdicts.corrected_by` names the model that decided.

`scripts/install-local-judge <model.gguf> <name>` installs the model and its on-demand service on the machine named in the setting. With `--lan` the service also listens for the other machines, which judge turns too; `local_answers.url` must then be an address they reach, such as `http://<machine>:11437`, and `semantic.allow_remote_embedding` must be on. The port has no password.

To hand the decision over, or back, with the comparison it rests on:

```bash
curl -s localhost:9989/api/decisions/moves -H 'content-type: application/json' -d '{
  "to": "local",
  "figures": {"labels": 1200, "from_right": 946, "to_right": 992, "difference_low": 0.0124, "difference_high": 0.0641},
  "source": "https://github.com/temet-ai/mike/issues/719"
}'
```

`to` is `local` or `judge` (the turn judge's own answers; `jev`, its name until 26 December 2026, still works), and `figures` may be left out. The call writes the move to `decisions.moves` and changes `local_answers.decides`. Call it again with the new figures when another model is installed under a new name. The move is what the decisions page shows in the opened row of the turn judge. Turning the setting off on the settings page works at once too; the page then says that the move was switched back.

The `local_answers` worker (`crates/mike-lessons/src/local_answers/`) looks once a minute for turns of the last 24 hours that the turn judge judged live, that the operator asked, and that have a next message. It asks the model about the ones it has not answered, oldest first and at most 40 a minute, and stores each answer in `decisions.local_answers`. It sends no request when no turn is waiting, so the model's server can stop when it is idle.

- When the server cannot be reached, takes longer than 60 seconds or answers with a 5xx status, nothing is stored. The worker waits two minutes, then twice as long after each further failure, up to 30 minutes, and takes the turns up again while they are under 24 hours old.
- A turn that ends three times in a row in a 5xx status or a timeout is stored as an error, and the worker goes on with the next turn. A server that cannot be reached does not count towards the three.
- When the reply names another model than `local_answers.model`, nothing is stored. The worker's record says which model runs and which name is set, and it waits as after any other failure.
- A 4xx status, or a reply without a probability for yes or no, is stored as an error. That turn is not asked again under the same question and model name.

| Setting | Default | Meaning |
|---|---|---|
| `local_answers.machine` | empty | The name of the machine that runs the model, as `mike machine list` gives it. Only the mike on that machine asks. Empty turns it off |
| `local_answers.url` | `http://127.0.0.1:11437` | Where the server listens. An address on another machine is refused unless `semantic.allow_remote_embedding` is on, because the text of the turn is sent to it |
| `local_answers.decides` | off | On, the local model decides whether a turn was corrected. It needs `local_answers.machine` |
| `local_answers.model` | `qwen3-4b-decisions-2` | The name stored with each answer. It must be the name the server gives its model, which is the `<name>` of the install script |
| `local_answers.corrections` | `built-in` | How this model's probabilities are read, per point and question, as JSON. The built-in ones belong to `qwen3-4b-decisions-2`. Set it together with the name of another model |

A changed setting counts from the worker's next minute, even while it waits after a failure. The prompt in `prompt.rs` is the exact text the model was tuned on, so changing a word of it needs a new model.

The decisions page compares the two in the opened row of the turn judge. The query is `crates/mike-base/src/llm/decisions/sql/weekly_local.sql`. It counts only the model of the newest answer, and only the turns that model answered, for the turn judge as well. Answers of earlier models stay in the table. The turn judge is still scored on what its own answers alone would have said, so the page shows it when the other answer falls behind. It takes the truth from labels Jev did not write: the operator's reaction (`operator_gold_axes`), else Claude's (`second_answer`). Second answers from before 26 December 2026 do not name a reaction and are left out. The turns the turn judge was unsure about are counted apart, against `sonnet_rejudge`.

This query lists the turns on which the two differ:

```sql
SELECT a.record_id, a.model, a.yes AS local_says_corrected, a.probability,
       r.composed -> 'verdict' ->> 'reaction' AS judge_reaction
  FROM decisions.local_answers a
  JOIN decisions.records r ON r.id = a.record_id
 WHERE a.error IS NULL
   AND a.yes <> (r.composed -> 'verdict' ->> 'reaction' = 'corrected')
 ORDER BY a.answered_at DESC
 LIMIT 50;
```

## How our own model is asked

`crates/mike-base/src/llm/decisions/ours/` sends every question of a call in one request to `POST /v1/systemone` of llama-server: the stored facts as one text, and the questions with their options (`sheet.rs`). The model reads the facts once and all questions in the same batch, and writes nothing. The facts are shortened to 8,000 characters, and to 5,000 for `leaf_judge` (`fit.rs`): on 70 reports whose outcome is known, 24,000 characters ordered right above wrong no better (81 against 80, where 50 is chance) and took 506 ms instead of 319. A server that answers 404 or 501 runs a model without that endpoint, and gets the questions one by one through `/v1/chat/completions` (`one_by_one.rs`).

**The model that answers on Dawid's machines** is `qwen3-4b-decisions-2`, which is not published. Since 26 December 2026, 16:31 SAST, it answers through `/v1/systemone` too: its file got two header entries, `qwen3.decision.type` and `tokenizer.chat_template.systemone`, and the second holds the text of `prompt.rs`. The weights did not change, and 61 of 61 answers stayed the same. It needs llama.cpp `b13721` or newer. All questions share one memory of 16,384 tokens (`-c 16384 -np 16 -kvu`). When several long calls fill it, the server drops all of them with "Context size has been exceeded"; the limit of 8,000 characters is there for that as well.

- The question of the [section above](#the-model-on-one-question-of-the-turn-judge) uses the old endpoint, which this server refuses. So `local_answers.decides` is off there and `local_answers.machine` is empty.
- `skill_trigger` is off there. It offers more than 52 skills, the most that the old way takes, and through the new endpoint one call would keep the graphics card busy for about ten seconds.
- Built-in corrections are left out there for `prod_detect`, `diagnostic_phrase`, `repeats_group` and `lesson_supply`'s `lesson_*` (setting `local_answers.corrections`): they made these points less often right. At `prod_detect` it was 67% with them and 83% without, on 74 labels from events.

**A model anybody can install** is `d1-2b`: `scripts/install-decision-model [--lan]` fetches `d1-2B-Q4_K_M.gguf` of [Liquid AI](https://huggingface.co/LiquidAI/d1-2B-GGUF) and llama.cpp's Vulkan release. Both are pinned by checksum; the model file's sha256 is `cffbc50726df43a4e398253e160e3ea1f36ae9c8707082eabe1744016f97220a`. Its licence, the [LFM Open License v1.0](https://huggingface.co/LiquidAI/d1-2B-GGUF/blob/main/LICENSE), allows every use, commercial use included, to a person or company with less than 10 million US dollars of revenue a year. It listens on port 11439, beside the model of `scripts/install-local-judge` on 11437, so two settings move every machine from one to the other, and back:

```bash
curl -s -X PATCH localhost:9989/api/settings/local_answers.url -H 'content-type: application/json' -d '{"value": "http://<machine>:11439"}'
curl -s -X PATCH localhost:9989/api/settings/local_answers.model -H 'content-type: application/json' -d '{"value": "d1-2b"}'
```

A changed setting reaches every machine within a second. In between, a call that meets the other model fails with `transport_error` instead of being stored under the wrong name.

### How often the two are right

Measured on 26 December 2026 (#1067). `d1-2b` did not take over, because of `lesson_supply`.

These labels come from Dawid's messages, from later events or from git. "Worst" is the kind of answer that a model gets right least often.

| Point | Cases | d1-2b | Worst | qwen3-4b-decisions-2, with its corrections | Worst |
|---|---|---|---|---|---|
| `turn_judge`, reaction | 88 | 94% | corrected, 41 of 44 | 93% | accepted, 41 of 44 |
| `correction_classifier`, clear words | 79 | 97% | no correction, 37 of 39 | 91% | no correction, 35 of 39 |
| `correction_classifier`, kinds Dawid set | 23 | 74% | no correction, 7 of 10 | 74% | no correction, 5 of 10 |
| `probe_session` | 29 | 97% | real session, 14 of 15 | 86% | real session, 11 of 15 |
| `prod_detect` | 29 | 93% | not a nudge, 13 of 15 | 79% | nudge, 8 of 14 |
| `mail_reply_link` | 40 | 60% | | 52% | |
| `leaf_judge` | 20 | 60% | met, 3 of 10 | 70% | met, 6 of 10 |
| `fleet_stop_check` | 20 | 65% | may not stop, 5 of 10 | 60% | may not stop, 3 of 10 |
| `change_author` | 78 | 42 right, 1 wrong name, 35 left open | | 52 right, 6 wrong names, 20 left open | |

- The wording and the cut-offs of `turn_judge` and `correction_classifier` were chosen with `d1-2b` on labels of the same kind. That favours it in these rows.
- `mail_reply_link`: always taking the newest message is right in 298 of 362 labelled replies, more often than either model.
- `change_author`: the cut-off of 0.5 also holds on 195 labels from git, where `d1-2b` gave 97 right names and 3 wrong ones and left 95 open.

Every other point only has labels written by Claude, and their wordings were chosen with such labels as well. There a figure shows agreement with Claude and nothing more. `lesson_supply`'s question whether a lesson fits is the largest of them: on 290 cases `d1-2b` agrees in 67%, `qwen3-4b-decisions-2` in 80% with its correction and in 86% without, and always saying no would agree in 70%. The [whole table](https://github.com/temet-ai/mike/issues/1067) is on #1067.

**Where the time of a call went** is in `usage.parts_ms` of its record. The parts add up to `latency_ms`:

| Part | Meaning |
|---|---|
| `turn` | Waiting for the one background call that may run at a time |
| `mike` | Building the text and reading the reply |
| `between` | The network and the server. With `/v1/systemone` it includes the reading; the server's journal has the start, the end and the number of tokens of each request |
| `read`, `write` | Reading the text and writing the answer, as `/v1/chat/completions` reports them |
| `unanswered` | A request that was still open when the time was up |

## Holds that go through anyway

A decision that holds something back leaves no outcome, so nobody learns when it was wrong. Each point that holds therefore has a share of its holds that goes through anyway, or a reason for none.

| Point | What it holds | Share | Why |
|---|---|---|---|
| `lesson_supply` | a lesson | 5% | Jev held 715 lessons and kept 719 in the week to 25 Dec 2026, so about 36 more lessons a week go out. A month gives about 150 scored holds, which puts the right-rate within 6 points. A wrong one costs a few lines in one prompt. The draw is wider in sessions that a program runs, see below |
| `thread_pick` | a work thread's card | none | About 7 calls a week. No share under a half would score the holds within months |
| `fleet_wake_check` | a wake for a seat that has mail | none | It wakes a working seat for nothing, and the mail reaches the seat on its next turn in any case. The point has no records in the last 30 days |
| `fleet_stop_check` | a seat's stop, once | none | A stop let through ends a task with work undone. Its push-backs already get a label from what the seat did next (`next_stop_facts`) |
| `needs_operator` | a question on its way to the coordinator | none | Not asked since 27 Nov 2026, and nothing records who answered |

`turn_guard_precheck`, `verifier_precheck`, `note_gate`, `wake_recheck` and `rule_check` held things too and are gone. `fleet_commit_message` only adds a warning.

**How lesson supply does it** (`crates/mike-lessons/src/reminders/supply_floor/let_through.rs`):

- `decision_labels.let_through_percent` sets the share, and `decision_labels.let_through_percent_programs` the share in sessions that a program runs: a fleet's seats, temet-work and mike's own jobs. A session started with `mike spawn` or in TemeT counts as a person's, because Dawid works in those himself. The draw depends on the session, its context and the lesson, so a lesson has one outcome per context: one that was let through can go out again there once its ten prompts are over.
- It applies to the lessons a client asks for with a prompt, which is all but one or two calls a week. Lessons from a recall and an agent's own lessons are not recorded as supplies, so they could not be scored.
- In a person's session, a lesson tied to a situation is let through only when the decision model says its situation has come up. In a program's session every held lesson can be picked. Without that, most holds could never be scored: from 25 December 2026, 20:46 UTC to 26 December, 12:15 UTC there were 459 holds, 94 could be drawn, and 2 were.
- A print session gets no verdict, so its holds cannot be scored. It keeps the narrower draw.
- A topic line is never let through. Its lesson was not given, so nothing would say whether the hold was right.
- The record keeps the model's answer in `hold`, and adds `let_through` and `let_through_chance`. The supply gets that chance in `memory.supplied_items.chance`, which is 1 for every other lesson.
- The supply verdict says whether the session used it. claude/sonnet gives that verdict, not the model that held the lesson. A verdict of Jev's or of our own model is left out of the right-rate below.
- A supply of this kind does not count towards retiring the lesson (`lessons/retire_by_outcome.sql`): the session got the lesson as an experiment.

The weekly right-rate of the holds:

```sql
SELECT date_trunc('week', supplied_at)::date AS week, count(*) AS let_through,
       count(hold_was_right) FILTER (WHERE writer NOT IN ('jev', 'our_model', 'unknown')) AS judged,
       count(*) FILTER (WHERE hold_was_right AND writer NOT IN ('jev', 'our_model', 'unknown')) AS right_to_hold
  FROM decisions.let_through_lessons GROUP BY 1 ORDER BY 1;
```

## Points that mike no longer asks

`ended_on`, `criteria_contract`, `criteria_source`, `steerer_checklist`, `step_class`, `rule_check`, `note_gate` and `commit_message` were last asked on 21 and 22 December 2026, `turn_guard_precheck` and `verifier_precheck` on 10 and 11 December, and `wake_recheck` on 14 November. `text_origin` went on 25 December: rules in code say who wrote a prompt and were right more often (#361). No code in this repository asks any of them. Their records and labels stay in the database and get no new labels.
