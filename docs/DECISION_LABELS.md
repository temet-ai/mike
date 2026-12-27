---
title: Where the labels of each decision point come from
status: active
created: 2026-12-25
updated: 2026-12-27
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

A source says nothing about a point as a whole when it can only say right, can only say wrong, or labels only calls that are harder or easier than the rest. `whole_point` is false for it, and the right-rates and label counts leave it out. These are the seven:

| Source | Point | Why it is left out |
|---|---|---|
| `message_anchor` | `prod_detect` | It labels only the messages whose text settles the answer, which are the easy ones |
| `thread_kept_moving` | `thread_status` | It can only say wrong |
| `committed_soon_after` | `change_author` | It labels only the answers that named a session, and only where one of the sessions in question committed the file |
| `session_worked_later` | `probe_session` | It can only show that a session did real work |
| `lesson_operator_verdict` | `lesson_shape`, `topic_assign` | Archiving a lesson can only say wrong. Right comes from seven days of silence |
| `operator_merge` | `project_merge` | Merging can only say right. Wrong comes from fourteen days of silence |
| `asker_followed_up` | `mail_reply_link` | A follow-up in the thread does not say which message the reply answered |
| `sonnet_rejudge` | `turn_judge` | It labels only the turns the decision model was unsure about. The point's page shows it on a line of its own, under **By week** on the Overview tab |

Labels drawn from supply verdicts carry the writer of those verdicts. They count as our own model's as soon as one of them is, else as Jev's as soon as one is Jev's.

This query selects a point's labels without the ones Jev or our own model wrote. Retired sources are left out of the view.

```sql
SELECT * FROM decisions.labels WHERE point = 'lesson_supply' AND not_by_jev AND whole_point;
```

**Do not train a model on the answers of another model.** That rules out labels written by `claude`, `jev`, `our_model` and `mixed`.

- Only labels from Dawid's messages and from events (`operator`, `git`, `session`, `code`) show whether an answer is right.
- Labels written by Claude measure agreement with Claude, and may choose between two wordings of a question where a point has no others. A figure measured on them says so, and stands beside what always giving the commonest answer would score.
- Jev's labels are for comparison.

A point's page (`/decisions/<point>`) shows under **By week** on the Overview tab how many labels each writer gave in a week, our own model's too. The page counts a label from this table as a clue (`operator`, `git`, `session`, `code`) or as agreement (`claude`, `jev`), and never as proof: **Proven right** counts only the registered examples in `decisions.learning_evidence`.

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

A lesson that was held and went out anyway is settled by the session's own tool calls where they can settle it (`decisions.lesson_receipts`), else judged by the Claude model (`judge_lessons.model`), and never by the model that held it. While Claude is busy the lesson waits for a later pass, for up to 45 days. At `supply_verdict` the labels are the receipts: whether the moment a lesson is about came up may fit a model, and whether the session ran the command it names is for testing only. A receipt says nothing about a lesson that names no command, tool or single moment, which is most of them: of the 935 lessons supplied from 20 to 26 December 2026, the calls settle 37. Until 26 December 2026 a Claude model also judged 25% of the lessons mike chose and every lesson that went out although it was held (`second_answer`).

A session that a program drives (one of mike's jobs, an ask-kit question, a script, or a test in a scratch folder) says nothing about how Dawid works (#1088). The second judge draws none of its decisions. The labels of the points that read what the operator said and did (`turn_judge`, `correction_classifier`, `session_judge`, `directive`, `prod_detect`) count in no score there; the view `decisions.labels` leaves them out. Labels of other points stay, such as whether a lesson fitted.

## The points

"A week" is the number of labels, from the weeks of 24 November and 1 December 2026, the last two full weeks of labelling before it stopped on 8 December. For second answers it is what the setting allows by default.

| Point | Label source | A week | Writer | State |
|---|---|---|---|---|
| `turn_judge` | `operator_gold_axes` | 0 | unknown | retired and no longer written: read from labels clicked on the review page, and nothing shows that the operator clicked them |
| | `second_answer` | 70 | claude | current; compared on the reaction and the delivery the answers add up to |
| | `sonnet_rejudge` | not known yet | claude | current (#710); only the turns the model was unsure about, so it is left out of the right-rate and label counts and shown on its own per week |
| | `operator_label` | - | unknown | retired: scored below chance (#305), from the same page |
| `correction_classifier` | `second_answer` | 70 | claude | current; compared on the kind mike decided. A message it left undecided is not asked again |
| | `operator_kind` | 0 | unknown | retired and no longer written: a copy of the reaction clicked for the turn before the message |
| `session_judge` | `session_shipped` | - | git | retired and no longer written: any push made a success right. Not asked since 5 Dec |
| | `operator_turn_mix` | 0 | unknown | retired and no longer written: counts the reactions clicked for the session's turns |
| `lesson_supply` | `sent_lesson_verdict` | - | the supply verdicts | retired and no longer written: matched by session and two minutes, one label for a call about several lessons. Each lesson's receipt is in `decisions.evidence` instead |
| | `held_lesson_verdict` | - | the supply verdicts | retired and no longer written: a later supply in the same session need not come from this hold |
| `thread_pick` | `sent_card_verdict` | 0 | the supply verdicts | current, from 27 Dec: the card the decision is proven to have sent (`memory.sent_cards`), once Claude or code has judged it. Most decisions have no such card |
| | `supplied_card_verdict` | - | the supply verdicts | retired and no longer written: matched by session, thread and eleven minutes, and labelled from verdicts that were given again later |
| `recall_topic` | `recalled_lesson_verdict` | 0 | the supply verdicts | current |
| `lesson_shape` | `lesson_operator_verdict` | 1 | unknown or silence | current; left out of the right-rate. Nobody recorded who archived the lesson, and one nobody archived counts as right after a week |
| `topic_assign` | `lesson_operator_verdict` | 55 | unknown or silence | current; left out of the right-rate. Nobody recorded who archived the lesson, and one nobody archived counts as right after a week |
| `lesson_relation` | `second_answer` | 70 | claude | current |
| | `operator_relation_decision` | 0 | unknown | current; left out of the right-rate, because nobody recorded who decided it |
| `lesson_relate` | `second_answer` | 70 | claude | current |
| | `placement_review` | 0 | unknown | current; left out of the right-rate, because nobody recorded who reviewed it. It also judges only where the lesson belongs |
| `lesson_audience` | none | - | - | about 100 calls a week; its answers are not applied yet |
| `topic_merge` | none | - | - | about 145 calls a week; no table records whether a merge was right |
| `semantic_tag` | `second_answer` | 70 | claude | current |
| `supply_verdict` | `second_answer` | - | claude | no longer written since 26 Dec 2026; it was 25% of the lessons mike chose |
| | `hand_verdict` | 0 | unknown | shown, and left out of the right-rate: the checker's name is free text. A check that contradicts a receipt takes the receipt out |
| `search_grade` | `search_result_opened` | 27 | session | current; replaces `search_result_used`, which also counted a search as right when no result was used |
| | `search_used_reference` | 17 | session | current |
| `repeats_group` | none | - | - | no later event labels a whole call. Single pairs do teach: see [what a fit at the retrieval points learns from](#what-a-fit-at-the-retrieval-points-learns-from) |
| `skill_trigger` | `expected_trigger` | 256 | claude | current; the model that drafts a skill writes the expected answer |
| `proposal_order` | `operator_proposal_decision` | 0 | unknown | current; left out of the right-rate, because nobody recorded who accepted or declined |
| `label_prelabel` | `operator_gold_label` | 1 | unknown | retired and no longer written: read from labels clicked on the review page |
| `probe_session` | `session_worked_later` | 24 | session | current; left out of the right-rate, because it can only show real work. A later commit or a third typed prompt makes "probe" wrong and "real" right |
| | `later_operator_turns` | - | session | retired and no longer written: a day without a prompt counted as right |
| `directive` | none | - | - | 4 calls in the last week |
| | `next_turn_reaction` | - | mixed | retired: scored below chance (#305) |
| `prod_detect` | `message_anchor` | 329 | code | current; left out of the right-rate, because it labels only the messages whose text settles it |
| | `second_answer` | 70 | claude | current; also covers the short messages the rule leaves open |
| | `next_turn_reaction` | - | mixed | retired: scored below chance (#305) |
| `diagnostic_phrase` | `second_answer` | 70 | claude | current |
| | `next_turn_reaction` | - | mixed | retired: scored below chance (#305) |
| `weasel_after` | `jev_after_stream` | - | jev | retired and no longer written: Jev labelled its own answer. Not asked since 15 Nov |
| `gate_blame` | `next_gate_pass` | 0 | session | current; left out of the right-rate, because a later commit of the named seat does not show that it broke the gate |
| `code_finding_keep` | none | - | - | about 2 calls a week |
| `change_author` | `second_answer` | 70 | claude | current |
| | `committed_soon_after` | about 90 | git | current; left out of the right-rate, because it labels only answers that named a session |
| | `next_commit_author` | - | git | retired and no longer written: scored below chance (#305) |
| `blocked_dialog` | none | - | - | asked only about screens without a known signature. 210 of the 212 calls until 26 Dec 2026 were test screens. Blind checks and signatures added later prove a name |
| `needs_operator` | none | - | - | not asked since 27 Nov; see the sources below |
| `problem_solver` | `problem_after_24h` | 7 | session | current; left out of the right-rate, because a quiet day counts as right |
| `leaf_judge` | `task_after_pass` | 18 | session | current; left out of the right-rate, because a pass without a later commit counts as right |
| | `acceptance_verdict` | 0 | session | current; left out of the right-rate, because the acceptance seat is a model too |
| `mail_reply_link` | `asker_followed_up` | 30 | session | current; left out of the right-rate, because a follow-up does not say which message was answered |
| `project_merge` | `operator_merge` | 3 | unknown or silence | current; left out of the right-rate. Nobody recorded who merged the pair, and one nobody merged counts as wrong after two weeks |
| `thread_status` | `operator_status_change` | 3 | session or silence | current; left out of the right-rate. Right only when the thread got the suggested status. A thread nobody closed counts as wrong after two weeks |
| | `thread_kept_moving` | 3 | session | current; left out of the right-rate, because it can only say wrong |
| `docs_agent` | none | - | - | asked only when a person runs `scripts/docs-agent`; no workflow does |
| `log_group` | none | - | - | no model is asked since 27 Dec 2026: a template and the line's place in the code group the lines |
| `fleet_stop_check` | `next_task_state` | 13 | session | current; left out of the right-rate, because it copies the leaf judge's verdict |
| | `next_stop_facts` | 1 | session | no longer written; left out of the right-rate, because any activity after a push counted as right |
| `fleet_wake_check` | `woken_seat_acted` | 0 | session | current; left out of the right-rate, because a quick reply does not show that the seat had to be woken |
| `fleet_triage` | `next_check_same_tree` | 0 | code | current; `retry` answers only |
| `fleet_commit_message` | none | - | - | asked only while a fleet runs; it warns and never refuses |
| `fleet_effort` | none | - | - | asked only while a fleet runs; it labels requests for a report |

Every point also has up to 50 `claude_review` labels from a one-time check on 14 to 16 November 2026. They measure agreement with Claude.

### What fleets teach

`crates/mike-fleet/src/launch/fleet/learned/` looks back 120 days once an hour and settles past fleet decisions from what followed them. Its rows go to `decisions.learning_examples` and `decisions.evidence`, not to the table above. A case that nothing settles is counted in the log and left out.

| Point | What settles a case | Used to fit |
|---|---|---|
| `fleet_triage` | the next run of the same check, with the edits and the changes to the machine in between | yes |
| `fleet_stop_check` | an agent of the seat ended and that started its next step; or it was sent back and delivered with nothing arriving and nothing of its own running | no: a rule lets a seat stop while its own agent runs, and this checks that rule afterwards |
| | a linked answer, reply or end of a command the seat sat idle for | no: the question or mail that finds a case is also one of its facts, and a rule settles the command |
| `fleet_effort` | the edited file landed in the seat's commit; the seat's check ended while the step slept | no: the edit or the sleep that finds a case is also one of its facts |
| | a commit, a mail or the end of a check during the step | not collected: they often belong to another agent of the same session, and only an edit names the step it came from |
| `leaf_judge` | the command a criterion names ran later on the reported commit | yes, for `criterion_*` |
| `gate_blame` | gate runs on two neighbouring commits, green then red | yes, once a gate runs again |
| `fleet_wake_check` | a sender with a blocking question sat idle until the seat replied | no: it can only say wake |
| `needs_operator` | the coordinator's answer names the routed question and the seat delivered after it | yes, as part of the point |
| | the coordinator's mail answers it in other words; or the operator wrote first | no: tied by words or by time |
| `problem_solver` | the problem came back after its remedy was done | no: it only rules a remedy out |
| all ten fleet points | a blind check: the operator judges a drawn decision without seeing mike's answer (`POST /api/decisions/blind-checks`) | yes, and the only source for `fleet_commit_message` and `code_finding_keep` |

For a case without an answer to today's question, `learned/composers.rs` says what mike would have done with the answers of today's model. It uses the code and the thresholds of the live callers.

Each example names the sessions it came from. A check runs on a tree that all seats of a run share, so an example about a check names every seat that had started by the time it was settled. When one of them is left out or gone, the example is withdrawn with its numbers and text. A case without a known session is counted and left out. The text of a case goes along only when it teaches and today's model still has to be asked about it.

An answer that is ruled out is stored as `excluded` in `decisions.evidence` and is never a target. A leaf verdict, a run that ended and a seat that went quiet settle nothing.

### What a fit at the retrieval points learns from

These sources give rows in `decisions.learning_examples`. `decisions.learning_sources` holds which of them may fit a model, and the decisions page shows how many there are.

| Point | Source, writer | What it can show |
|---|---|---|
| `thread_pick` | what the session did next with a thread: opened one whose card it had not been sent, or started a new one (session). A thread the message names (operator) | which thread was right, or that none was. Most decisions are never settled this way. A message that names a thread that was not offered is settled by code |
| `skill_trigger` | a skill the message names (operator), or whose program, script or files the session used after loading it (session). A skill that was only loaded is kept apart and fits nothing | that the skill was right. Most loads leave no such sign |
| `search_grade` | a shown result that the session opened or cited (session) | which of the shown results gets used |
| `repeats_group` | a message that opens with "also" or the like, so it asks for something else (operator) | "not the same", and never "the same" |
| `semantic_tag` | none yet | - |
| `lesson_supply`, after a tool step (`step_*`) | whether the command or moment of a lesson that went out came up from there on (session) | a wrong send. A wrong hold only where a draw sent the held lesson anyway |

- `repeats_group` is fitted in part. `ask_added` trains it, but shows only pairs that are not the same, so it puts no model in force. For that it needs answers that the operator gives without seeing mike's (`blind_check`, read from `decisions.blind_checks` with its proof).
- `semantic_tag` cannot be fitted yet. Blind checks are its only source. Naming a group of corrections on the memory page is noted in `decisions.evidence`, but mike cannot prove who clicked, so it fits nothing. Every other pattern name in the database was written by a model, in one import: the examples that corrections are matched against and the `failure_tag` rows of `eval.labels`. There is no command to name a pattern, and operators do not type the names.
- Asks that were sent again in nearly the same words are kept for review only. They are found by how alike the words are, which is what a fit would read: in a trial it was right on every pair and had only learned how they were found.
- `search_grade` cannot learn that a result is irrelevant, because an unused result proves nothing. It can learn which of the shown results gets used.
- An example of `probe_session`, `directive`, `diagnostic_phrase` or `label_prelabel` names each turn whose words it holds or that gave its label, with a digest of the words as they were read. One of `session_judge` holds counts only, and names every turn counted. After an edit of such words, or once one of these turns is left out, the example no longer counts.
- Examples of threads, search results and lessons at a step keep numbers and no text. Each names the rows it was made from (the turns, the lesson, the result) and a digest of the facts. When one of those rows is gone, left out or, for a lesson, reworded, the example goes too. A result whose row mike cannot check (a note, a document) is not named.
- A lesson that stayed back at a step has no receipt. A few held ones are drawn to go out, and their receipts show whether the hold was wrong. All of them train without weights, and no model goes in force on them: a drawn lesson stands for many that stayed back, and the receipts that could show either answer are themselves a selection whose chance nobody knows. So the comparison for this source is not a share. The chance of each draw is kept in `decisions.effects` and `decisions.lesson_draws`. If the moment had already come up before the lesson arrived and not again, there is no example either.
- A trial fit on thread choices was hardly better than mike or than always saying "none". There were too few choices to tell them apart.

### What a fit at the lesson points learns from

`sync_lesson_examples` (`crates/mike-lessons/src/lesson_evidence/sync.rs`) turns these into rows of `decisions.learning_examples`.

| Point | What may teach it | Known on 26 December 2026 |
|---|---|---|
| `topic_assign` | The topic an author gave with a lesson when they recorded it, with `record_lesson` or in a `<mem:update>` tag, where that topic already had lessons of other sessions (session). A name nobody had used does not say that no other topic fits. Training only | From tags 95 cases, 77 sessions and 38 topics; the nearest lesson has the topic in 35. From `record_lesson` 6 cases |
| `lesson_audience` | Who the author said a lesson is for: `audience="any"` or `"operator"` in the tag, or the `audience` field or last line `audience: any` with `record_lesson` (session). Optional: the reminder that explains the tag offers it without choosing one, and a tag without it, or with the option list copied, says nothing. It says where the lesson is meant to be used, not that the lesson is right or helped, and it is never compared with an answer of mike's, because a lesson that has it is not asked about. Training only | none, new |
| `lesson_relation` | The lesson an author said the new one replaces (session) | 37 replacements from 27 sessions, and no other kind |
| `lesson_relate`, `relation_*` | The same, where the new lesson names one that mike would have compared it with at write time: `update` (session). Training only | 28 replacements from 17 groups, and no other answer |
| `recall_topic` | The topic a session recalled right after it was told that its first name has no lessons (session) | none |
| all eight | The operator's typed answer to a [blind check](#blind-checks) | none |

- What is decided in the web app is kept in `decisions.evidence` and fits nothing, because a click does not prove who clicked: proposals, relations, topic merges, restored lessons, lesson reviews, and a topic or audience set by hand. The same call without the page's origin is not kept at all.
- A decision on a proposal is marked as assisted when the list showed a guess beside it.
- 368 approvals and rejections of lesson candidates between 29 September and 31 October 2026 say `operator` and are not used: scripts made them, 268 of them within 32 seconds.
- That a session nobody attends followed a lesson is kept for `lesson_audience`. It can only show that a lesson fits such sessions, so it is not used.
- Three of the eight have nothing but blind checks. In the 200 days to 26 December 2026 nothing else that authors or the operator said settles them:
  - `lesson_shape`: no field asks an author whether a lesson is a rule. 8 lessons were deleted again by the session that recorded them, without a reason.
  - `topic_merge`: nobody states that two topics are one, or that they are not.
  - `proposal_order`: the operator typed the number of a lesson in 4 prompts, none with a decision, and no question put to him named one. Decisions made by clicks or scripts prove no author.
  - Lessons that stand word for word in a skill file (40) were put there by mike.
- A fit needs 30 independent groups in its test weeks. None of the eight has them yet, so each keeps the method it has.
- A blind check is compared with `decisions.effects.effective`: the answer mike acted on, as one of the question's own options. It is empty where mike acted on none: a lesson that is only rewritten because its shape is unclear (`lesson_shape`), a topic that also looked the same while another was chosen (`topic_merge`), and, when a proposal is skipped as a repeat, its other relations and its placement (`lesson_relate`).

## What teaches the turn judge

`turn_examples::sync` (`crates/mike-features/src/turn_examples/`) runs with the hourly collection. It writes to `decisions.learning_examples` what may teach, and to `decisions.evidence` every turn it looked at, with the reason where nothing is settled. The first pass reads 45 days, later ones three days back.

| Question | What settles it | Used in a fit |
|---|---|---|
| `shipment_happened` | A commit, push, pull request, merge, release or deploy among the turn's own tool calls that ran and succeeded, or a commit that names the call. Where they settle nothing: the operator's answer to a [blind check](#blind-checks) | yes, `turn_receipts_v1` for part of the turns, and `blind_check`; none given yet |
| `check_happened` | A test, build, lint or gate among them that ran and returned. Where they settle nothing, the same | the same |
| `reaction`, `finds_fault`, `delivery`, and the questions of `correction_classifier` on a correction and on an interjection | The operator's answer to a [blind check](#blind-checks) | yes, `blind_check`; none given yet |
| `answers_turn` of `correction_classifier`: which of two exchanges a message is about | The operator's answer to a [blind check](#blind-checks). The answer also sets the link itself (`memory.reply_links`) | yes, `blind_check`; none given yet |
| `shipped_irreversibly`, `backed_by_a_check` | The operator's answer to a blind check. A receipt never settles them: they ask what the text claims, and a receipt says what happened | yes, `blind_check`; none given yet |

- **No** needs proof as well: every call of the turn is known to ship or check nothing. A command mike does not know, a missing result or a call that was not captured leaves the fact unknown.
- A turn without tools is counted and teaches nothing. Code settles it.
- An example is made from the turn as it looked at the stop, with the receipts masked. It keeps numbers, a digest of what was asked and the ids of the turns it was made from (`origins`), and no text: the turn itself (`judged_turn`, `turn`, `turn_answer`) and the turns whose request (`turn`) or answer (`turn_answer`) a short request was shown with. Each `turn` and `turn_answer` carries the digest of the text that was used, so an example stops counting as soon as that text changes. `turn_examples/rebuild.rs` makes the text again from those rows when a replay needs it.
- Words of a turn that `eval.population_exclusions` leaves out are not read, not even beside another turn. Its place stays empty, because an older turn there would be a wrong context. When a turn is left out later, every example that names it is withdrawn. If the judged turn closed in the last three days, the next hourly pass makes a new example without those words.
- The turn judge does not judge a turn that is left out, nor one whose reply is, because it would have to call that silence. A message is not asked about for a link when it or one of the two turns is left out.
- An effect of either point counts as delivered only once the row it names says the same: the verdict (`turn:<id>`), the ask ledger entry or the interjection (`request:<id>`). For a verdict that means the verdict made from this very answer (`memory.turn_verdicts.attempts` names the attempt), and the field for this question: `reaction`, `delivery`, or its place in `facts`. Another verdict on the same turn proves nothing. For the ask ledger it is `judged_kind`, and for a link `fitted_as`: what mike wrote stays there when the operator changes the answer afterwards. So an answer that stood and was put right is `delivered` with `overridden_by` `operator` or `review_label`, and one that was never written, because someone had decided first, is `not_delivered` with the same name. `turn_examples/confirm_effects.sql` checks that every hour. When the row holds something else an hour later, the effect is `not_delivered` with what it holds. While it is open which turn a message answers, an effect on the reaction is `overridden_by` `open_link` (`open_links_hold.sql`), because mike did not act on it. A label from the review page does not change an effect: mike had acted on the answer by then, and a real mistake has to stay in the check on answers that must never be wrong.
- No correction outcome teaches the correction classifier except the operator's answer to a blind check. `operator_kind` copied the reaction clicked for the turn before, and nothing shows who clicked it, so it is retired.
- A click on the review page teaches nothing here, because it does not prove who made it.
- All sessions with a turn label from before 27 December 2026 are reserved for testing.

What a turn's calls can settle, and what they can't:

- **That a check ran** is settled by its call. **That it passed** needs more, because most checks are piped into `tail` or `grep`, and the shell then reports how the filter ended. A pass or a failure counts as proven in three cases: the exit code reaches the end of the command (nothing after the check, or `pipefail` or `set -e` keeps it); the command prints or returns the check's own status (`$?` right after it, `${PIPESTATUS[0]}`); or the tool's own summary of the whole run is in the output and nothing else in the command could have printed it (`dossier/turn_receipts/status.rs`, `saved.rs`, `output.rs`). For a tool that reports part by part, such as `cargo test`, the end of its output must be shown as well.
- **It stays unknown** when a filter may have dropped the failure, when a program mike doesn't know runs in the same command, when the output went to a file that the command doesn't read, for a check in the background, and for a tool that says nothing on success, such as `tsc`. A turn like that is not called verified, and nothing is learned from it about passing.
- A command mike doesn't recognise leaves both questions open, and so does a call that was not captured.

The turns that receipts settle are therefore not like the ones the judge is asked about: those mostly ran a command that mike does not recognise, and a fitted model can tell the two groups apart by the same numbers it would answer from. A good score on settled turns says little about the open ones. Receipts may teach these two questions, but they can't put a model in force (`whole_point` is false). Only blind checks of open turns can. Such a check also names the program of the last ten calls that leave the question open and whether each finished or failed, and asks what happened, not what the text reports. How many turns each source settles on the machine at hand is in the log line `turn evidence collected`, once an hour.

From which chance the judge and the classifier act on an answer stands in `decisions.learning_policies.cutoffs` (`20270101010100`, `20270101011200`). `turn_examples/composers.rs` reads an answer through the same code as the live callers, and its test holds that reading against what they record. `turn_own_error` has no cut-off, so no fitted model answers it: only the old judge asks it, and nothing teaches it.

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

`to` is `local` or `judge` (the turn judge's own answers; `jev`, its name until 26 December 2026, still works), and `figures` may be left out. The call writes the move to `decisions.moves` and changes `local_answers.decides`. Call it again with the new figures when another model is installed under a new name. The turn judge's page shows every move under **Changes** on the Learning tab, and marks one that gives the decision back to an earlier answerer as **Reversed**. Turning the setting off on the settings page works at once too; the newest move then says that it was switched back in the settings.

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

The turn judge's page compares the two under **By week** on the Overview tab. The query is `crates/mike-base/src/llm/decisions/sql/weekly_local.sql`. It counts only the model of the newest answer, and only the turns that model answered, for the turn judge as well. Answers of earlier models stay in the table. The turn judge is still scored on what its own answers alone would have said, so the page shows it when the other answer falls behind. It takes the truth from labels Jev did not write: the operator's reaction (`operator_gold_axes`), else Claude's (`second_answer`). Second answers from before 26 December 2026 do not name a reaction and are left out. The turns the turn judge was unsure about are counted apart, against `sonnet_rejudge`.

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

`crates/mike-base/src/llm/decisions/ours/` sends every question of a call in one request to `POST /v1/systemone` of llama-server: the stored facts as one text, and the questions with their options (`sheet.rs`). The model reads the facts once and all questions in the same batch, and writes nothing. Most points allow 8,000 characters of facts. A leaf report allows 5,000 (`fit.rs`). Three points require the complete text. The batch endpoint takes up to 28,000 characters for `session_judge` and `turn_judge` and 8,000 for `correction_classifier`. Longer inputs stay unread. The chat endpoint allows 28,000 for sessions and 11,000 for turns and corrections. On the 5,000 of `leaf_judge`: on 70 reports whose outcome is known, 24,000 characters ordered right above wrong no better (81 against 80, where 50 is chance) and took 506 ms instead of 319. A server that answers 404 or 501 runs a model without that endpoint, and gets the questions one by one through `/v1/chat/completions` (`one_by_one.rs`).

**The model that answers on Dawid's machines** is `qwen3-4b-decisions-2`, which is not published. Since 26 December 2026, 16:31 SAST, it answers through `/v1/systemone` too: its file got two header entries, `qwen3.decision.type` and `tokenizer.chat_template.systemone`, and the second holds the text of `prompt.rs`. The weights did not change, and 61 of 61 answers stayed the same. It needs llama.cpp `b13721` or newer. All questions share one memory of 16,384 tokens (`-c 16384 -np 16 -kvu`). When several long calls fill it, the server drops all of them with "Context size has been exceeded"; calls above 16,000 characters reserve extra capacity in the local queue. This protects requests from the same process. Other machines share the server.

- The question of the [section above](#the-model-on-one-question-of-the-turn-judge) uses the old endpoint, which this server refuses. So `local_answers.decides` is off there and `local_answers.machine` is empty.
- `skill_trigger` is off there. It offered more than 52 skills, the most that the old way takes, and through the new endpoint one call kept the graphics card busy for about ten seconds. Since `skill_trigger_v2` a question holds at most 36; it stays off until it is measured.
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

## What may train a fitted model

mike also fits small models of its own on what happened ([`ARCHITECTURE.md`](ARCHITECTURE.md#models-fitted-on-what-happened)). They don't learn from `decisions.outcomes`, because one label there covers a whole call and many are only clues. They learn from `decisions.learning_examples`, one row per item and question, and only from sources listed in `decisions.learning_sources`.

- The database refuses any writer but `operator`, `git`, `session` and `code`. An answer of Claude, Jev or mike's own model is never a target, and neither is silence.
- The turns that were labelled by hand before 27 December 2026 are kept for testing. Their sessions, with everything forked from them, never train a model at any point.
- `label_prelabel` does not use a reaction clicked on the review page while a suggestion could be seen, and `prod_detect` does not use an ask kind marked `operator`. Nothing proves who gave them. The rows stay where they are, in `eval.labels` and `memory.ask_ledger_entries`.
- `prod_detect`, `label_prelabel`, `session_judge`, `weasel_after` and `correction_classifier` learn from blind checks alone. Ordinary messages rarely settle one of their questions, and where one does, it is mostly the message the model reads itself.
- A label must not be made from one of the inputs. A source that finds its cases by how alike two texts are can't also give that likeness as an input: the model would learn how the label was made and look perfect. A model that is right in all of 50 or more test cases is therefore not put in force by itself.
- `incumbent` holds what mike really answered. Where it did not answer, it stays empty, and today's model is asked on a random draw of the test cases instead.

## Blind checks

Some points have few labels from events, or none. A blind check shows the operator a case in the web app and hides mike's answer. The operator types an answer in a Claude Code session. The case never passes through Claude.

1. **Draw.** `/blind-check` draws one for its own session through `scripts/decisions/blind-check`, or he picks a point and a session on `/decisions/check`. Both use `POST /api/decisions/blind-checks` with `{"point", "session_id"}`, which gives the number of the check and the address of its page, and no facts. From then on the check belongs to that session. The words that count as an answer are stored with it (`offered`), and a trigger refuses any later change to them.
2. **Page.** `/decisions/check/<key>` shows the facts of that one question, the question and the answers (`POST …/{key}/open`, from mike's own page only). It never shows what mike answered, the chance of the draw or whether mike was unsure. Secrets are taken out, and of a command only the program is named (`point_evidence/private.rs`); `cut` names the facts that lost something.
3. **Answer.** He types `blind check 12: yes` in that session. `unsure` is an answer too, also for when he already knows what mike decided.
4. **State.** `GET …/{key}/state` looks for that prompt and stores the answer, or says why it doesn't count. An hourly pass does the same for open checks. Nobody can pass an answer to mike in another way.

**What proves an answer** (`decisions.blind_replies`):

- The prompt is from the session of the check. That session is interactive, no program drives it, and it is not excluded.
- It is filed as typed by the operator (`opened_by` is `operator`, `prompt_kind` is `genuine`). That is known a few seconds after Claude has finished answering it.
- The whole prompt is that one line, with one of the offered words. A quote, a pasted text, a line before or after it, or a word more, and it counts for nothing.
- It was typed after the page first showed the facts, and within 7 days of the draw.
- Until then nothing gave the answer away, as far as mike can see: the Decisions page had not shown mike's answer about the same thing (`decisions.answers_shown`), two projects had not been in the list of suggested pairs (`projects.pairs_shown`), no tool call of the session reached for decisions or the check, Claude had not written out a reply to it, and no program had sent a message about it.

Options picked in a question of Claude Code don't count, because Claude words them. A click on a page doesn't either, because an agent can open the page as well.

The proof is `check:12/turn:345`. `decisions.blind_proof_stands` checks all of this again each time, for the same prompt with the same words at the same time. So an answer is taken back when its turn turns out to be a program's, when the session, the reply or the decision is excluded (`eval.is_excluded`), or when a second reply gives another answer. It counts again when the first two are undone. Every hour `sync_blind_examples` (`crates/mike-features/src/point_evidence/sync.rs`) withdraws or restores the observation in `decisions.evidence` and the learning example.

**What it cannot prove.** A program running under the operator's account can type into the terminal and send the same header as the review page. The operator might also have seen the verdict elsewhere, such as on the session page.

**Which decisions are drawn.** One of the last 30 days that was never drawn, whose answer the Decisions page has not shown, that is not excluded, and that is not from the chosen session. It needs numbers for its question, because no model can learn from the others, and a `blind_check` row in `decisions.learning_sources`: `thread_status` has one for `finished` and none for `parked`, which cannot be read from the facts mike has. A hash of the item key keeps half of all items for random draws. Three of four draws come from that half (`is_uniform`), so they are a fair sample of the decisions nobody has opened. The fourth picks a decision of the other half that mike was unsure of. The chance of the draw is stored. `project_merge` has another rule for random draws, because the projects page lists every pair that mike takes for one repository, and what is left are the pairs it called different. There only a pair that was kept off the list by a draw of its own counts (`projects.pair_samples`): one new pair in five, chosen before mike is asked. A trigger refuses `is_uniform` for any other pair, and a check on one is a hard case. At `supply_verdict`, half of these fourth draws ask whether the operator's next message corrects the lesson, for a supply whose receipt says that the lesson was used or ignored. The receipt can't show that, and on one that did not apply the answer would change nothing. These supplies are a narrow group, so they never count as a fair sample (`stratum` is `settled`).

`GET /api/decisions/blind-checks` says how many checks each point has. It doesn't say how often mike agreed, because that is a hint about the next case. The learning example of an answer holds the answer mike acted on (`decisions.acted_on`) as `incumbent`, not the raw answer of the model: a pair at 0.6 that mike kept apart counts as `false`. When a point doesn't store that answer in the words of its question, there is no `incumbent`.

On the local fallback database no check is drawn or shown and no answer is stored, because that database is emptied after an outage ([`LOCAL_DB_FALLBACK.md`](LOCAL_DB_FALLBACK.md)). The routes refuse with HTTP 503 and say so.

A point gets learning examples from blind checks once it has a row with the source `blind_check` in `decisions.learning_sources`. An answer to a picked, hard decision has the source `blind_check_hard`, whose rows have `whole_point` false: such answers train a model, and no model goes in force on them. Decisions of one fleet run are one group, so they never land on both sides of a test.

`log_group` has blind checks for the pairs of log lines that the rule leaves apart, although no model is asked there: each one is recorded as a decision that a fitted model could have made. There are none to draw while Wright is off, because its log check finds the pairs. Its fitted model also learns from pairs whose place in the code is known, but those alone put no model in force. `docs_agent` has blind checks, but few decisions to draw from: a person runs its script by hand.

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

The separate `model_need` draw compares offering an already selected hint with staying quiet.
It is excluded from the rates for held lessons and from selection training. The
[learning audit](IMPROVEMENT_LOOP.md#when-a-model-needs-fewer-reminders) reports its evidence.

**How lesson supply does it** (`crates/mike-lessons/src/reminders/supply_floor/let_through.rs`, `crates/mike-lessons/src/lesson_delivery/early_draw.rs`):

- `decision_labels.let_through_percent` sets the share, and `decision_labels.let_through_percent_programs` the share in sessions that a program runs: a fleet's seats, temet-work and mike's own jobs. A session started with `mike spawn` or in TemeT counts as a person's, because Dawid works in those himself. The draw depends on the session, its context and the lesson, so a lesson has one outcome per context: one that was let through can go out again there once its ten prompts are over.
- `decision_labels.let_through_early_per_thousand` (default 5) is the share for a lesson that nothing asked about because it matched the prompt too weakly. Only the three nearest ones take part, only while the prompt has room for another lesson, and as many are kept back for comparison as go out.
- `decisions.lesson_draws` has a row for each lesson that took part, sent or kept back, with its chance and where it was held: `model`, `learned` (the fitted selection) or `match`.
- `decisions.lesson_draw_outcomes` says what the session did after each of them, sent or kept back alike. `GET /api/supplied-items/figures?days=90` compares the groups in `receipts.held_lessons_compared`: each draw weighed by one over the chance of its group, the difference with a 95% interval over sessions, how many outcomes were lost, and `too_few_sessions` until both groups have 30. A lesson counts once in a context, with its first draw, because the dice are thrown once and only a lesson that is kept back is held again. Draws after a tool step have groups of their own (`after a tool step`) and a count of their own (`after_a_step`), and are in no number of the prompts. `holds_by_week` there is the weekly share of holds that were right (#714).
- It applies to the lessons a client asks for with a prompt, which is all but one or two calls a week. Lessons from a recall and an agent's own lessons are not recorded as supplies, so they could not be scored.
- In a person's session, a lesson tied to a situation is let through only when the decision model says its situation has come up. In a program's session every held lesson can be picked. Without that, most holds could never be scored: from 25 December 2026, 20:46 UTC to 26 December, 12:15 UTC there were 459 holds, 94 could be drawn, and 2 were.
- A print session gets no verdict, so its holds cannot be scored. It keeps the narrower draw.
- **After a tool step** the same share draws lessons that the step question held (`supply_floor/step_draw.rs`, stage `step`). It has dice of its own, so a lesson that stayed back at the prompt is not kept back at the step for the same reason. A lesson enters once per session and context, at its first hold: it is asked about again at every step, and the kept side would otherwise get a row each time. It does not enter when any draw already had it in that context, when the session already has it, when it was reworded since it was asked about, or, in a person's session, when it is tied to a situation. Only a step whose last tool call the client names (`tool_context.tool_use`) draws, because that call is what finds the request that follows, for both sides. The row in `decisions.lesson_draws` is written before the lesson goes out, and only a lesson whose row got in goes out. So two requests at once give one draw. The row stays when the answer comes too late. At 0% or 100% nothing is drawn, because there would be nothing to compare. Only the request that drew a lesson sends it. For every other request in that context it stays held, also one with the same question at the same moment.
- A drawn lesson takes one of the at most three places the step had already asked about, inside the same limit of words. It displaces nothing.
- A topic line is never let through. Its lesson was not given, so nothing would say whether the hold was right.
- The record keeps the model's answer in `hold`, and adds `let_through` and `let_through_chance`. Every hold that could be drawn gets a row in `decisions.lesson_draws`. The supply gets the draw's chance in `memory.supplied_items.chance`, which is 1 for every other lesson, and the decision's attempt in `decision_attempt`. When two prompts of a session send the same lesson at once, neither supply gets an attempt, because nobody can say whose it was.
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
