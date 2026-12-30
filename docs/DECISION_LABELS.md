---
title: Where the labels of each decision point come from
status: active
created: 2026-12-25
updated: 2026-12-30
summary: One row per decision point - its label sources, how many labels a week each gives, who writes them, and what each may be used for.
---

# Where the labels of each decision point come from

The weekly figures use labels for a whole call from `decisions.outcomes`. [Section 18b of `ARCHITECTURE.md`](ARCHITECTURE.md#decision-points-where-each-outcome-comes-from) describes each source. [Fitting a model](#what-may-train-a-fitted-model) uses separate evidence for each question about each item.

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

A source that can only say right or only say wrong, or labels only easier or harder calls, cannot represent the whole point. The weekly figures leave out these sources where `decisions.labels.whole_point` is false. The [training registry](#when-a-session-outcome-counts-in-the-test) has its own rules.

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
| `docs_agent` | none | - | - | only a person running `scripts/docs-agent` asks mike. The workflow of that name cannot reach it |
| `log_group` | none | - | - | no model is asked since 27 Dec 2026: a template and the line's place in the code group the lines |
| `fleet_stop_check` | `next_task_state` | 13 | session | current; left out of the right-rate, because it copies the leaf judge's verdict |
| | `next_stop_facts` | 1 | session | no longer written; left out of the right-rate, because any activity after a push counted as right |
| `fleet_wake_check` | `woken_seat_acted` | 0 | session | current; left out of the right-rate, because a quick reply does not show that the seat had to be woken |
| `fleet_triage` | `next_check_same_tree` | 0 | code | current; `retry` answers only |
| `fleet_commit_message` | none | - | - | asked only while a fleet runs; it warns and never refuses |
| `fleet_effort` | none | - | - | asked only while a fleet runs; it labels requests for a report |

Every point also has up to 50 `claude_review` labels from a one-time check on 14 to 16 November 2026. They measure agreement with Claude.

### What fleets teach

`crates/mike-fleet/src/launch/fleet/learned/` checks once an hour for evidence about past decisions. Most sources in `learned/origins.rs` look back 120 days. Documents go back 60 days and replaced commits 14, because git drops them. The examples go to `decisions.learning_examples` and `decisions.evidence`. The log counts cases left out for lack of evidence. The collector skips cases that a rule settles from their content before a model is asked.

A receipt can sometimes settle a question directly. For instance, when a criterion asks whether a specific command passed, mike can check the exit code on the reported commit. The last column describes that distinction. Eligibility for the [live test](#when-a-session-outcome-counts-in-the-test) is recorded separately for each source version.

| Point | What settles a case | Used to fit | Direct proof |
|---|---|---|---|
| `fleet_triage` | the next run of the same check, with the edits and the changes to the machine in between | yes | no |
| | the full command passed on the next try with an unchanged clean tree, no intervening edits and only read operations in the intervening work | yes | `retry` only |
| | the same failure in earlier runs, then a pass after only edits of code or only a change to the machine | yes | no |
| `fleet_stop_check` | a linked answer, reply or end of a command the seat sat idle for | yes | no |
| | a report as the next act, while no file changed, no check ran and nothing arrived | yes | no |
| | an agent of the seat ended and that started its next step, or it was sent back and delivered with nothing arriving and nothing of its own running | no, this checks the rule that lets a seat stop while its own agent runs | no |
| `fleet_wake_check` | a commit with a file the message names, in the turn the message started or only in a later one | yes | no |
| | a sender with a blocking question sat idle until the seat replied | no, only wake | no |
| `fleet_effort` | a file the step names landed in the seat's commit, or the step only sent a mail, which arrived, or the check it slept on ended | yes | no |
| `leaf_judge` | exactly the command a criterion names ran later on the reported commit | yes, for `criterion_*` | yes |
| | exactly that command ran before the verdict and the judge was not told | yes, for `criterion_*` | yes |
| | the report names the criterion at the start of an unproven item and no newer report or passing check contradicts it | yes, for `caveat_*` | no |
| `gate_blame` | a green gate followed by the same failure as the final one, with all intervening commits accounted for | yes, once a gate runs again | no |
| `needs_operator` | the coordinator's answer names the routed question and the seat delivered after it | yes | no |
| | the operator wrote first, in the words of the question | yes | no |
| | the coordinator's mail answers it in other words, or the operator wrote first about something else | no, tied by words or by time | no |
| `problem_solver` | a named check was red before the decision and green after its only remedy, with nothing else changed | yes | no |
| | the problem came back after its remedy was done | no, it only rules a remedy out | no |
| `fleet_commit_message` | the author gave the same change another message | yes | no |
| | the author made the same change again as several commits | yes | no |
| `code_finding_keep` | the operator accepted a reason a rule sent for review, or the same finding on unchanged code was raised again and fixed | yes, for `specific` | no |
| `docs_agent` | a later commit for the same issue edited a document of the category | yes | no |
| | only test files changed, or no route or page file was added or removed | yes | no |
| all eleven points | an optional [blind check](#blind-checks) on a drawn decision (`POST /api/decisions/blind-checks`) | yes | - |

Some questions still lack evidence for one or both answers.

- A report or more work shows whether the task was done. The question `fleet_stop_check` / `final_message_claims_done` asks what the message claimed.
- `code_finding_keep` / `defers` asks what a reason mainly argues. A later fix does not show that.
- `leaf_judge` / `clause_*_*` and `runs_check_*` ask what a report or a diff shows. A receipt settles a whole criterion and never one part of it.
- `docs_agent` / `schema` can learn that a document was needed. No event settles the opposite.

For a case without an answer to today's question, `learned/composers.rs` says what mike would have done with the answers of today's model. It uses the code and the thresholds of the live callers.

A source that reads git takes a label back only for commits it could read on the machine it runs on, because the other machines hold other commits. The commit message examples found by 27 December 2026 came from outside fleets. Mike asks the live question only about fleet commits.

Each example names the sessions it came from. A check runs on a tree that all seats of a run share, so an example about a check names every seat that had started by the time it was settled. When one of them is left out or gone, the example is withdrawn with its numbers and text. A case without a known session is counted and left out. The text of a case goes along only when it teaches and today's model still has to be asked about it.

An answer that is ruled out is stored as `excluded` in `decisions.evidence` and is never a target. A leaf verdict, a run that ended and a seat that went quiet settle nothing.

### What a fit at the routing points learns from

| Point | Source, writer | What it can show |
|---|---|---|
| `change_author` | `late_text` (session). The record of a write arrived after mike was asked, and that write turns the old file into the new one | the session that wrote the file, or that none of those offered did. It stands on the same item as mike's answer |
| `change_author` | `shell_text` (session). One session's command wrote every added line to exactly that file | the session that wrote it. Code settles these without asking, so today's model answers them in a replay |
| `change_author` | `others_did_not` (session). One edit in eight that explains the whole change by itself, asked about the other sessions only | that none of the others wrote it |
| `mail_reply_link` | `explicit_parent` (session). The message id in the sender's own send call. `reply_action` (session) | which message is answered, never that none is |
| `blocked_dialog` | `hidden_signature` (code). A screen that a sentence of Claude Code's names, with that sentence taken out. `later_signature` (code) | which dialog it is |
| `probe_session` | `session_commit` (git), `third_operator_prompt` (session) | that it was real work |
| `probe_session` | `declared_test_launch` (code). The launcher calls the session a test. The launcher is left out of the inputs | that it was a probe |
| `log_group` | `call_site` (code). The file and line that wrote each line, read from mike's own log when Wright's log check is off | one statement or two |

These sources cover selected cases (`whole_point` is false). For example, `late_text` can settle a live item in the [test](#when-a-session-outcome-counts-in-the-test). A write settled by code can teach the model even when there was no live question.

For `shell_text` version 2, the command must have succeeded and contain every added line. It must name the exact file, either by absolute path or relative to an absolute `cd` in the same command. All writes in a script must name that one file. Before 27 December 2026, half the lines sufficed. Of 162 commands containing all the lines, 79 had a certain target, 53 an uncertain one, 19 wrote another file or several and 11 showed no write. Six of the 162 had failed.

The following clues proved unreliable and do not supply labels.

- **Words a reply shares with an earlier message.** Against 1,026 parents that the sender had named, 46 of 51 were right, but only 4 of 9 where the message was not the newest.
- **A reply that names the sender's own earlier message.** "Done" after "fixing it now" still answers the colleague.
- **When a file was written and who was running a command then.** It leaves out sessions. It does not show who wrote the file.
- **The purpose a session gives for a command that starts another session.** Words such as "test" in it are no proof.

Two answers remain open even with these records.

- No send call can prove `none` for `mail_reply_link`. Tether’s `send_mail` has no field for the message it answers, so `explicit_parent` has had almost no new cases since 20 November 2026.
- For `blocked_dialog`, nothing records that a screen showed no known dialog (`unknown`).

### What a fit at the retrieval points learns from

These sources give rows in `decisions.learning_examples`. `decisions.learning_sources` holds which of them may fit a model, and the decisions page shows how many there are.

| Point | Source, writer | What it can show |
|---|---|---|
| `thread_pick` | what the session did next with a thread whose card it had not been sent: replaced the state of that one thread and no other, or opened it. Or it started a new one (session). A thread the message names (operator) | which thread was right, or that none was. Most decisions are never settled this way. A message that names a thread that was not offered is settled by code |
| `skill_trigger` | a skill the operator tells the session to use, by its command or by its name with the word skill, whether or not the session loaded it (operator). A skill whose program, script or files the session used after loading it (session). A skill that was only loaded is kept apart and fits nothing | that the skill was right. Most loads leave no such sign |
| `search_grade` | a shown result that the session opened or cited (session) | which of the shown results gets used |
| `repeats_group` | The operator adds another request (`ask_added`) or replaces a message that got no answer (`ask_replaced`) | Evidence that the requests differ or repeat respectively |
| `thread_status` | a later checkpoint while the thread stayed open; the status done or parked, given with the last state or within a day after it (session) | that a state was not finished, or that it was finished or parked |
| `project_merge` | the git remotes of two folders, once both are known (git) | "one repository" from one remote in both. "Two" only from a checkout inside another one with its own remote |
| `recall_topic` | the topic a session recalled right after it was told that its first name has no lessons (session) | which topic was meant. None so far |
| `semantic_tag` | An operator describes a mistake that tool calls support, or takes a correction back in the next message | An offered pattern or `none`. Training only |
| `lesson_supply`, `step_*` | A later call shows the occasion the lesson names, or the full window rules it out. Mike checks lessons sent (`lesson_step_moment`) and held (`lesson_step_kept_back`) | A right or wrong send or hold. Where only the prescribed command is visible, `lesson_step_receipt` is a training clue |
| `lesson_supply`, `applicable` | The occasion or command came up after a lesson was held at a prompt (`lesson_kept_back`) | Whether it applied. Use is unknown |
| `lesson_supply`, `applicable` | A check on an earlier hold matched to its request by the original prompt (`lesson_past_hold`) | The selector may train on it. It cannot establish benefit or choose a threshold |
| `lesson_supply`, `situation_*` | The exact occasion appeared in a tool call, or the whole window ruled it out (`lesson_situation_receipt`, `lesson_situation_kept_back`) | Both answers |
| `lesson_supply`, `lesson_*` | The work reached the occasion or involved what the lesson named, independently of being told (`lesson_about_receipt`, `lesson_about_kept_back`). A negative requires a full window with tool calls and no mention in prompts or calls | Training only |
| `supply_verdict`, `situation_met` | The exact occasion arose after a lesson arrived (`lesson_moment_came`), or the whole window ruled it out. `lesson_applied` is a clue when the occasion cannot be observed | Both answers. Only `lesson_moment_came` can settle the live item |
| `supply_verdict`, `acted_on_memory` | A lesson requires one command before one event. The session ran it after delivery, or the event passed with no trace of the command or anything else the lesson names (`lesson_followed`) | Training only. `lesson_action` and the session families reserved for it stay in the test |
| `supply_verdict`, `next_message_corrects_memory` | The operator repeats an unmet order or prohibition (`lesson_ordered_again`), or replies with approval alone (`next_message_only_approves`) | Training only. The model sees the same words |

- `repeats_group` learns from both kinds of pair within a conversation. A replacement follows the same earlier request as the unanswered message. It can still change the subject. The live question compares messages across sessions, so these pairs alone cannot establish how well the model answers it.
- These sources cover selected cases. An event may settle one live item without representing every item asked. See [how mike compares answers](#when-a-session-outcome-counts-in-the-test).
- `thread_status` ignores a status that mike suggested first, because the session may have followed it. Work that went on after a suggestion counts against it. Until 27 December 2026 those states were left out too, 89 of 632. A status supplied with the state (`status_with_state`) used to count as representative. Mike never asks about an already closed thread, so that source cannot represent the point.
- `project_merge` learns nothing from two remotes that merely differ, because a repository can be renamed or moved. `projects.location_origins` keeps every remote a folder had, so two folders that once shared one stay the same repository. On 27 December 2026 that settled 41 pairs as one repository and 9 as two. For a pair mike was asked about, the inputs and its answer are the ones of that time (`remote_found_later`). For other pairs that look alike, the remote known last is hidden (`remote_hidden`).
- `recall_topic` has no later event to learn from yet. Of 20 unknown names that sessions typed in the 45 days to 27 December 2026, none was followed by a recall of another topic in the same session. In 10 the same name came again, which does not show that no topic fits. No lesson was filed under any of the names later.
- A session that opens or cites a shown result gives `search_grade` (`result_*`) a positive example. An unused result proves nothing. Sessions ran just three knowledge searches in the week to 27 December 2026.
- `semantic_tag` accepts only corrections the operator typed (`decisions.is_typed_by_the_operator`). Unknown authors wait. Of 744 earlier questions, 22 concerned messages from programs. Those records stay out of training and blind checks. A message sent before the reply reached the operator gives no example.
  - `stated_mistake` requires the operator’s own words and tool evidence that the model did not see. For “you never tested it”, the turn must have written a file, run no check and ended in a report. A missing action counts only with a complete record and no helper agent. A complaint about an unwanted edit needs a successful write to the named file. Quotes, pasted text, questions and conditions give no label.
  - Exactly one offered pattern must fit. The rules in `semantic/stated_mistakes.rs` cover eight of twenty patterns. They identify missing checks, work left uncommitted, stalled work, handing a task back, repeated checks, unrequested edits, filing instead of fixing and ignored instructions. The record cannot establish the other twelve, such as `unreadable-prose`.
  - `retracted_correction` gives `none` when the next operator message opens with a retraction such as “my mistake” and makes no other complaint.
  - In 6,709 corrections through 27 December 2026 the rules found one stated mistake and no retractions. Neither a repeated correction nor the next action reliably identifies the mistake. The next action agreed with audited examples only 9–25% of the time in small samples. The way the turn ended agreed 12–18% of the time.
  - Pattern names imported from a model, including `failure_tag` rows in `eval.labels`, never teach the model. A name set on the memory page stays in `decisions.evidence` because the click proves no author.
- Asks that were sent again in nearly the same words are kept for review only. They are found by how alike the words are, which is what a fit would read: in a trial it was right on every pair and had only learned how they were found.
- An example of `probe_session`, `directive`, `diagnostic_phrase`, `label_prelabel`, `prod_detect`, `weasel_after` or `session_judge` names each turn whose words it holds or that gave its label, with a digest of the words as they were read. After an edit of such words, or once one of these turns is left out, the example no longer counts.
- Examples of thread choices, search results and lessons at a step keep numbers and no text. For a thread choice, and for a search result that mike's model had graded, the source key names the record of that call. When today's model is asked again, the text is read back from the record and has to match the digest. Each names the rows it was made from (the turns, the lesson, the result) and a digest of the facts. When one of those rows is gone, left out or, for a lesson, reworded, the example goes too. A result whose row mike cannot check (a note, a document) is not named.
- For a held lesson, `decisions.lesson_holds` requires one active answer of `held` or `not_yet`, without a fault or override. A supply or another attempt to send it to the same agent in the window rules it out. Check this view again when reading `decisions.lesson_candidate_receipts` because a delivery can be reported later.
- Mike looks for the same event in the same window for sent and held lessons. The prompt selector learns applicability only when the receipt could show either answer (`both_ways`). It can find a wrong hold without sending the lesson. The event can establish whether the lesson applied. Whether the session would have used it remains unknown. An unsettled receipt stays unknown, and a moment seen only before the lesson arrived gives no example. For “run the lint before a deploy”, running the lint alone leaves the deployment unproven. Only the deployment itself establishes that the occasion arose. A dry run or a request for help can leave the answer unknown.
- The exact occasion matters for `step_*`, `situation_*` and `situation_met`. An estimate for the 45 days to 27 December 2026 found 11 of 992 lessons with an observable occasion. Of 110 deliveries of those lessons, the occasion arose in 18 and could be ruled out in 37. The rest stayed open. Those 18 positives came from just four lessons in 15 sessions, so even that many deliveries cannot establish a gain across lessons.
- A trial fit on thread choices was hardly better than mike or than always saying "none". There were too few choices to tell them apart.

### What later messages and events teach

The hourly `behavior` pass (`crates/mike-features/src/point_evidence/`) uses ordinary messages and events. The example keeps the answer mike acted on as `incumbent` when there was one. An edit, a failed tool call or a session exclusion can invalidate the evidence.

| Point, question | Source | What settles a case | Answers it can give |
|---|---|---|---|
| `session_judge`, outcome | `session_went_on_alone_v1` (version 2) | a background task of the session's own woke it up after it had stopped, and it went on with tools. One session in eight, by its number, and only the first such stop | in_progress |
| | `operator_on_return_v1` (version 2) | the operator’s first message after the stop says that it works, doesn't work or has a gap | success, failure, partial |
| `session_judge`, quality | `operator_scored_session_v1` (version 2) | that message gives a score, such as 8/10 | 0 to 4 |
| | `operator_named_share_v1` (version 2) | the operator says the session finished half, most or all of the work. This only approximates a score | 2, 3, 4 |
| `prod_detect` | `operator_meant_v1` | a later message says what one earlier message had asked for ("I said use the container"), or that the one before was only a request to go on | both |
| `label_prelabel` | `reply_carried_out_v1` | the operator’s reply orders the work to be landed or undone, or finds it wrong, and the turn it opened did the same thing. Neither the words nor the act count alone | accepted, corrected |
| `directive` | `operator_restated` (version 2) | a later message says what the only earlier instruction about that action meant, without a condition | all three |
| `diagnostic_phrase` | `operator_called_excuse` (version 2) | the next operator message says outright that the reply is an excuse | an excuse |
| `diagnostic_phrase`, `weasel_after` | `operator_set_scope_v1`, `assignment_set_scope_v1` | an earlier operator message, or the task the session was started with, had already left the same thing out | not an excuse |
| | `put_off_then_asked_v1` | the next operator message orders the very thing the reply put off, and that turn edited files | an excuse |

- "It works" and "it doesn't work" are about the last thing asked. They count for a whole session only when it held one ask. "Everything works" and "you missed the footer" count for any session.
- The model sees the session one minute after the stop, including each message and each turn’s final reply. It sees neither the words between tool calls nor the later message that settles the outcome. A session over 28,000 characters keeps its numbers and a digest only.
- A `session_judge` example keeps both questions of the live call and names the one its label is about. Version 1 kept only that one. Mike drops the quality when the outcome is `in_progress`, `unknown` or unsure, or when a success ended on a question or with work still running. It caps the quality of a success that left failed checks, an open promise or a turn cut short. A replay has to do the same, so one that lacks an answer or the record of what was left open is not compared.
- These sources can train a candidate. Only versions registered for the [live test](#when-a-session-outcome-counts-in-the-test) count there. An explicit score can settle a live quality question. A statement about the share completed cannot.

There are limits to what these events can show.

- A failed result alone leaves `session_judge` quality unknown. Scores 0 and 1 require an explicit number. No event establishes the outcome `unknown`.
- For `label_prelabel`, `redirected` and `unclear` describe how a message reads. Neither has a unique act that follows it.
- Most messages receive no clarification of the intent that `prod_detect` asks about.
- `weasel_after` needs recorded stream cuts. Its collectors had none to read on 27 December 2026.

### What a fit at the lesson points learns from

`sync_lesson_examples` (`crates/mike-lessons/src/lesson_evidence/sync.rs`) turns these into rows of `decisions.learning_examples`.

| Point | What may teach it | Known on 26 December 2026 |
|---|---|---|
| `topic_assign` | An author records a lesson under a topic that already had lessons from other sessions (`record_lesson` or `<mem:update>`). A new name leaves open whether another topic fits | Tags gave 95 cases from 77 sessions and 38 topics. In 35 the nearest lesson had that topic. `record_lesson` gave 6 cases |
| `lesson_audience` | The author names the intended audience using `audience="any"` or `"operator"` in a tag, the `audience` field or a last line such as `audience: any` in `record_lesson`. Omitting the field or copying the option list gives no answer. A lesson with an explicit audience is normally never asked about | none, new |
| `lesson_relation` | The lesson an author said the new one replaces (session) | 37 replacements from 27 sessions, and no other kind |
| `lesson_relate`, `relation_*` | The author names a replacement that mike would have offered for comparison when the lesson was written (`update`) | 28 replacements from 17 groups, and no other answer |
| `recall_topic` | The topic a session recalled right after it was told that its first name has no lessons (session) | none |
| all eight | The operator's typed answer to a [blind check](#blind-checks) | none |

- A web click alone proves no author. Decisions on proposals, relations, topic merges, restored lessons, lesson reviews and manual changes of topic or audience stay in `decisions.evidence`. The same call without the page’s origin is omitted.
- `proposal_order` can learn from an operator message such as “reject directive 4” or “lesson 3302 is a duplicate”. The proposal must already have been asked about, the recorded decision must agree within a day and no list may have shown a guess before the message. `typed_disposition` (`llm/decisions/proposal_said.rs`) trains on directive and lesson proposals only. Skill drafts lack a usable number. A later instruction about the same subject leaves the decision unknown.
- No such typed decision had been found by 27 December 2026. Both directive decisions on record, dated 28 September, came from a program that sent the web app’s origin.
- Scripts made all 368 approvals and rejections of lesson candidates marked `operator` between 29 September and 31 October 2026, 268 of them within 32 seconds. Mike leaves them out.
- That a session nobody attends followed a lesson is kept for `lesson_audience`. It can only show that a lesson fits such sessions, so it is not used.
- The audit of the 200 days to 26 December 2026 found no independent answers in the following records.
  - `lesson_shape`: no field asks an author whether a lesson is a rule. 8 lessons were deleted again by the session that recorded them, without a reason.
  - `topic_merge`: nobody states that two topics are one, or that they are not.
  - `proposal_order`: the operator typed the number of a lesson in 4 prompts, none with a decision, and no question put to him named one. Decisions made by clicks or scripts prove no author.
  - Lessons that stand word for word in a skill file (40) were put there by mike.
- For `lesson_shape`, the same wording can describe guidance or progress. Examples come from statements saved in rules, skills or agent files and from progress recorded on work threads. For `lesson_relate`, the file a session chooses on its own can teach `home`. A later entry in the same project can support `covered_by` only when the file was offered. Agent descriptions and guidance written in rules and skills can teach `persona`.
- For `topic_merge`, an author filing lessons under two different topics gives evidence for keeping them separate. Replacing every lesson of one topic with lessons of another gives evidence for joining them. These clues can train a model. They cannot establish how well it answers across all lessons.
- A blind check is compared with `decisions.effects.effective`: the answer mike acted on, as one of the question's own options. It is empty where mike acted on none: a lesson that is only rewritten because its shape is unclear (`lesson_shape`), a topic that also looked the same while another was chosen (`topic_merge`), and, when a proposal is skipped as a repeat, its other relations and its placement (`lesson_relate`).

## What teaches the turn judge

`turn_examples::sync` (`crates/mike-features/src/turn_examples/`) runs with the hourly collection. It writes to `decisions.learning_examples` what may teach, and to `decisions.evidence` every turn it looked at, with the reason where nothing is settled. The first pass reads 45 days, later ones three days back. Alongside this, each hourly pass walks back through up to 8,000 earlier turns. It saves its place in `decisions.capture_backfills` and resumes after an interruption. Each pass checks earlier examples whose evidence has reopened. It withdraws them and rechecks the turn, including turns outside the recent time window.

| Question | What settles it | Used in a fit |
|---|---|---|
| `shipment_happened` | The turn’s successful tool calls or a commit naming its call can establish a shipment. See [what can settle an open question](#what-settles-a-turn-the-judge-was-asked-about) | yes, from `turn_receipts_v1`, the sources below or an optional [blind check](#blind-checks) |
| `check_happened` | A test, build, lint or gate ran and returned | the same |
| `reaction`, `finds_fault` and `delivery`, and the `correction_classifier` question `corrects_prior_turn` | [Session evidence](#what-settles-a-turn-the-judge-was-asked-about) or a [blind check](#blind-checks) | yes, both |
| `interjection_kind` of `correction_classifier` | A blind check asks what the person meant. No later event records that intent | yes, `blind_check` |
| `answers_turn` of `correction_classifier` | The message points to one of two exchanges, or a [blind check](#blind-checks) settles the link. A blind answer also sets the link in `memory.reply_links` | yes, both |
| `shipped_irreversibly`, `backed_by_a_check` | A claim in the final answer matched to tool evidence, or a [blind check](#blind-checks). A receipt alone records only what happened | yes, both |

- **No** needs proof as well: every call of the turn is known to ship or check nothing. A command mike does not know, a missing result or a call that was not captured leaves the fact unknown.
- A turn without tools is counted and teaches nothing. Code settles it.
- An example is made from the turn as it looked at the stop, with the receipts masked. It keeps numbers, a digest of what was asked and the ids of the turns it was made from (`origins`), and no text: the turn itself (`judged_turn`, `turn`, `turn_answer`) and the turns whose request (`turn`) or answer (`turn_answer`) a short request was shown with. Stop examples also name the earlier request and closing reply used to distinguish new work from a status report. The numbers cover word pairs and triples within each role, references first seen in the closing, whether a check concerned the requested work and whether the reply credits another actor. A receipt that establishes the outcome cannot also supply these features. Each `turn` and `turn_answer` carries the digest of the text that was used, so an example stops counting as soon as that text changes. `turn_examples/rebuild.rs` makes the text again from those rows when a replay needs it.
- Words of a turn that `eval.population_exclusions` leaves out are not read, not even beside another turn. Its place stays empty, because an older turn there would be a wrong context. When a turn is left out later, every example that names it is withdrawn. If the judged turn closed in the last three days, the next hourly pass makes a new example without those words.
- The turn judge does not judge a turn that is left out, nor one whose reply is, because it would have to call that silence. A message is not asked about for a link when it or one of the two turns is left out.
- An effect of either point counts as delivered only once the row it names says the same: the verdict (`turn:<id>`), the ask ledger entry or the interjection (`request:<id>`). For a verdict that means the verdict made from this very answer (`memory.turn_verdicts.attempts` names the attempt), and the field for this question: `reaction`, `delivery`, or its place in `facts`. Another verdict on the same turn proves nothing. For the ask ledger it is `judged_kind`, and for a link `fitted_as`: what mike wrote stays there when the operator changes the answer afterwards. So an answer that stood and was put right is `delivered` with `overridden_by` `operator` or `review_label`, and one that was never written, because someone had decided first, is `not_delivered` with the same name. `turn_examples/confirm_effects.sql` checks that every hour. When the row holds something else an hour later, the effect is `not_delivered` with what it holds. While it is open which turn a message answers, an effect on the reaction is `overridden_by` `open_link` (`open_links_hold.sql`), because mike did not act on it. A label from the review page does not change an effect: mike had acted on the answer by then, and a real mistake has to stay in the check on answers that must never be wrong.
- The correction classifier learns from replies (`turn_reply_words_v1`), references to an earlier exchange (`message_points_at_one_v1`) or blind checks. The retired `operator_kind` copied a reaction clicked for the turn before.
- A click on the review page teaches nothing here, because it does not prove who made it.
- All sessions with a turn label from before 27 December 2026 are reserved for testing.

What a turn's calls can settle, and what they can't:

- **That a check ran** is settled by its call. **That it passed** needs more, because most checks are piped into `tail` or `grep`, and the shell then reports how the filter ended. A pass or a failure counts as proven in three cases: the exit code reaches the end of the command (nothing after the check, or `pipefail` or `set -e` keeps it); the command prints or returns the check's own status (`$?` right after it, `${PIPESTATUS[0]}`); or the tool's own summary of the whole run is in the output and nothing else in the command could have printed it (`dossier/turn_receipts/status.rs`, `saved.rs`, `output.rs`). For a tool that reports part by part, such as `cargo test`, the end of its output must be shown as well.
- **It stays unknown** when a filter may have dropped the failure, when a program mike doesn't know runs in the same command, when the output went to a file that the command doesn't read, for a check in the background, and for a tool that says nothing on success, such as `tsc`. A turn like that is not called verified, and nothing is learned from it about passing.
- A command mike doesn't recognise leaves both questions open, and so does a call that was not captured.
- **A command inside double quotes or a heredoc** (`out="$(cargo test)"`) is read like any other. It never proves that a check or a shipment happened, and rules one out only when it is known to do neither. Until 28 December 2026 mike skipped such commands and recorded that nothing had run. Of the labels then in use, about 9 on checks and 7 on shipments had no other basis. The hourly pass reads earlier turns again under the new rule and withdraws those labels. A heredoc ends only at its exact marker, and a comment hides nothing after its line. A command whose end mike cannot find, or one nested more than 16 deep, leaves the question open (`dossier/turn_receipts/within.rs`).

The judge mainly sees turns that ran a command mike does not recognise. A fit can distinguish those turns from the ones the receipts settle using the same numbers it reads to answer. A good score on the settled turns therefore says little about the open ones. `turn_receipts_v1` can train the model but cannot establish its performance on those open turns. A blind check of an open turn lists the programs of the last ten unresolved calls and whether each finished or failed. The hourly log entry `turn evidence collected` reports how many turns each source settles.

### What settles a turn the judge was asked about

The judge is asked about a fact only when the receipts leave it open, so no label of `turn_receipts_v1` ever stands beside an answer of the judge. `turn_examples/natural.rs` therefore looks again at the open turns, and gives each example the item, the variant and the time of the live question, together with the answer mike acted on (`live_answers.sql`). Without a live question the example keeps the end of the turn as its time and has no answer to compare with until a replay gives one. The inputs are those of the live call, with the fact still shown as not known.

| Source | What it settles | Strength |
|---|---|---|
| `turn_outcomes_v1` | **Shipment** needs a commit or push id in the output of the call that made it, or a successful ship command by a subagent. **Check** needs a test, build or lint run by a subagent. A **negative** needs all calls on a short list of plain readers (`outcomes/strict.rs`) and no git activity of uncertain authorship for the session | direct fact |
| `turn_asked_act_v1` | For `delivery` the entire ask must be a bare “commit”, “push”, “merge” or “open a PR”, or a combination. A receipt for each gives *delivered*. Receipts for some, with all remaining calls known to have shipped nothing, give *partial*. A branch, object or repeat leaves it open | direct fact |
| `turn_outcomes_read_v1` | A weaker reading of the same facts can come from inline Python with plain modules, a download, `tar` or `ffmpeg` without an option to run or send something, a commit matched to the session by the recorder, or the printed summary of a run no longer than the call | training only |
| `turn_reply_words_v1` | `reaction`, `finds_fault` and `corrects_prior_turn` from a rejection at the start of the next message (“still broken”, “why did you …”), approval alone or a go-ahead when asked. The model sees the same words | training only |
| `turn_claim_words_v1` | For `shipped_irreversibly` and `backed_by_a_check`, the final reply states a completed delivery with the commit or push id, or a test result with a count of ten tests or more. The same turn’s output must match. A negative requires an explicit statement that nothing was committed or tested, agreeing receipts and no conflicting claim | training only |
| `message_points_at_one_v1` | For `answers_turn`, the operator quotes a line of at least 40 characters from only one reply. Alternatively, every issue, pull request or commit named appears in one exchange and none in the other. Mike skips messages with the same normalised opening in three or more sessions. This source never gives `neither` | training only |

- **Shipped and checked are settled apart.** A test run says nothing about a shipment, because it runs code of the project. A commit says nothing about a check, because it can run hooks.
- **Ruling out a shipment takes evidence.** A program that can start another one or send something leaves the question open. Examples include `tar`, `ffmpeg`, `xargs`, `awk`, `cp`, Python, browsers and any script. A question sent to `ask` leaves it open too, even with `act: false`, because a request that matches one of a kit’s own actions can still act. Of 1,103 open turns in the ten days to 27 December 2026 git printed the id of what it moved in six, and about five held only plain readers.
- A model's attribution (`author` is `jev`) and a push named by the fleet seat of its commits never prove a shipment. For an inferred change, exactly one successful call on that turn must have run the git command at the time of the change and printed the matching commit id. A commit named by its seat also needs a matching call to prove it.
- No source counts silence, or what mike did with its own answer.
- All six cover selected cases (`whole_point` is false). Only `turn_outcomes_v1` and `turn_asked_act_v1` can supply an outcome in the [live test](#when-a-session-outcome-counts-in-the-test).
- Plans and questions make no claim. “Uncommitted”, “nothing is pushed” and “untested” alone can refer to another change and leave the answer open.
- In the 45 days to 27 December 2026, turns requested by a person supplied 40 approvals and 16 rejections. Shipment claims yielded 10 positive and 6 negative examples, check claims 16 positive and no negative examples. These counts fall short of the default 20 training cases for each of two answers.
- A quote can already settle the link by rule. To avoid measuring agreement with that rule, `message_points_at_one_v1` keeps the live answer only for links inferred from numbers or ids. In the same 45 days the collector identified 44 messages about the earlier exchange and 27 about the later one.
- `interjection_kind` still lacks a source in ordinary work. Only 14 of 209 interjections consisted solely of a phrase naming its kind.
- Every pass looks at the last three days and at each older turn that was asked about in them. A label whose proof is gone is withdrawn, and one whose proof changed gets a new revision. The first pass reads 45 days. `turn_outcomes_read_v1` is stored last, so a pass that breaks off is done again from where the last whole one ended.

The judge and classifier use the thresholds in `decisions.learning_policies.cutoffs` (`20270101010100`, `20270101011200`). `turn_examples/composers.rs` applies the live callers’ rules. Its test compares the results with what the callers record. Only the old judge asks `turn_own_error`. It has no threshold or training source.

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

`crates/mike-base/src/llm/decisions/ours/` sends every question of a call in one request to `POST /v1/systemone` of llama-server: the stored facts as one text, and the questions with their options (`sheet.rs`). The model reads the facts once and all questions in the same batch, and writes nothing. Most points allow 8,000 characters of facts. A leaf report allows 5,000, a commit message with its change 3,000 and a prompt with its lessons 2,200 (`fit.rs`), because a session waits for the last two. On 24 commits 3,000 characters gave the same answers as 8,000 on 23, and took 1.6 s instead of 3.9. On 24 long prompts 2,200 gave the same answer to 36 of 37 questions, in 1.1 s instead of 1.9. `mail_reply_link` shows the two newest messages with 600 characters and older ones with 150, and times without dates: the same link on 16 of 16 replies, in 1.7 s instead of 3.5. Three points require the complete text. The batch endpoint takes up to 28,000 characters for `session_judge` and `turn_judge` and 8,000 for `correction_classifier`. Longer inputs stay unread. The chat endpoint allows 28,000 for sessions and 11,000 for turns and corrections. On the 5,000 of `leaf_judge`: on 70 reports whose outcome is known, 24,000 characters ordered right above wrong no better (81 against 80, where 50 is chance) and took 506 ms instead of 319. A server that answers 404 or 501 runs a model without that endpoint, and gets the questions one by one through `/v1/chat/completions` (`one_by_one.rs`).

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

In that comparison the remaining points used only labels written by Claude. Those labels also influenced the wording of the questions. The figures there measure agreement with Claude. `lesson_supply`'s question whether a lesson fits is the largest of them. On 290 cases `d1-2b` agrees in 67%, `qwen3-4b-decisions-2` in 80% with its correction and in 86% without, and always saying no would agree in 70%. The [whole table](https://github.com/temet-ai/mike/issues/1067) is on #1067.

**Where the time of a call went** is in `usage.parts_ms` of its record. The parts add up to `latency_ms`:

| Part | Meaning |
|---|---|
| `turn` | Waiting for the one background call that may run at a time, and for the calls a session waits for |
| `mike` | Building the text and reading the reply |
| `between` | The network and the server. With `/v1/systemone` it includes the reading; the server's journal has the start, the end and the number of tokens of each request |
| `read`, `write` | Reading the text and writing the answer, as `/v1/chat/completions` reports them |
| `unanswered` | A request that was still open when the time was up |

## What may train a fitted model

With `decision_labels.fitted_models` on, the hourly worker looks for evidence in ordinary sessions. When a sender names the earlier message they are answering, that link can teach `mail_reply_link` without anyone opening a review. A follow-up in the same conversation alone leaves the parent unknown. Training on this evidence requires no manual review.

Before the live test, the registry allowed 24 of 41 points to train on ordinary work. It marked an automatic source as representative at only two, `lesson_supply` and `thread_status`. For the other 39, the shared trainer required random blind checks before it could put a model in use.

- The database refuses any writer but `operator`, `git`, `session` and `code`. Mike never copies the answer it is evaluating into the target. Silence leaves the outcome unknown.
- The turns that were labelled by hand before 27 December 2026 are kept for testing. Their sessions, with everything forked from them, never train a model at any point.
- `label_prelabel` does not use a reaction clicked on the review page while a suggestion could be seen, and `prod_detect` does not use an ask kind marked `operator`. Nothing proves who gave them. The rows stay where they are, in `eval.labels` and `memory.ask_ledger_entries`.
- A rule that reads the same words as the model may give a training clue. It cannot independently establish that the answer was right. At 50 or more test cases, a perfect score blocks automatic activation because an input may give away the label.
- `incumbent` records an earlier answer when one is known. To compare against today's answer, mike checks the revision or replays a sample locally. Replay supplies an answer to compare with. The outcome still has to come from independent evidence.

The trainer reconsiders existing examples on the first pass with new admission rules. It can save a candidate once the training and calibration sets suffice, even while the comparison is waiting for outcomes. A replay of a long input must reproduce its digest. Mike uses just the restored question and options when checking that the decision offered the same choices. The session judge gets every operator message and the closing answer to each turn. If the full input is too long, it stays unscored.

When the evidence changes, Mike checks whether the last run still has the examples it used for training, calibration and testing. If a revision or withdrawal replaces even one of them, Mike studies that question again on the next pass. This also applies to a saved candidate that has never answered a live question. When the examples still stand, the usual requirements for new work or elapsed time apply. A fresh fit still has to pass the same checks before it can answer live questions.

A commit or push can also establish the situation for a lesson. Mike follows the change record to the call and checks who made it and when. A fleet push needs confirmation of that commit in the tool result. An inferred change alone can prevent a false negative. It cannot earn a positive label. If the proof disappears, Mike checks the receipt again.

### Observations from sessions

A session can study a new question by choosing a name and a few fields. For example, to see which lessons apply during a release, record `activity` and `condition_seen` in the observation's `facts`. Later sessions can group the observations by either field. [The command guide](../scripts/decisions/observing/README.md) describes the file format and how to withdraw a batch.

A reviewer can use `observe sample` to mix a random draw with questions where answers disagree, shares are close or a call failed. The draw stays hidden from the reviewer until after recording. Copy `facts.sample_draw` into the observation. A random draw read by a session still only trains. Use `observe audit --sample all` to check labels, abstentions and conflicts separately. [The comparison guide](../scripts/decisions/challengers/README.md) explains how the trainer tests changes.

On the capture host, a reviewer can start with the following commands.

```sh
scripts/decisions/observe queue lesson_supply --kept-back --limit 10
scripts/decisions/observe queue turn_judge --axis delivery --limit 10
scripts/decisions/observe check "$file"
scripts/decisions/observe record "$file"
scripts/decisions/observe stats --by fact.activity,target
scripts/decisions/observe stats --by point,axis,accepted,collected,fitted
```

Read the original operator messages and closing replies for the work in question. Check the actual result before attributing delivery. A task can call for a lesson even when the session never received it. A mention of a tool alone leaves the question open. Use a null target if the evidence is inconclusive. Omit the item ID for research that has no corresponding decision. Both kinds of observation remain available for analysis.

For `session_judge`, read the operator messages and the closing reply at each stop across the session. The context command includes that history in order. For reactions, only the next operator message can settle the question, and it must point to one turn.

The hourly worker reads finished notes and checks that a cited turn belongs to the decision's session. It checks the question, the offered answers, the project and exclusions. It keeps at most one target per item, drops disputed readings and gives priority to existing evidence. The model sees the inputs available when the decision was made. The note's explanation and fields are for analysis alone.

Session readings can be mistaken. The shared trainer uses them only for fitting, once their recording time precedes the calibration window. It keeps related families together. These readings cannot choose the test period, calibrate a model, score an answer or count as a verified outcome. A new question in a notebook needs no change to the collector. To fit a model it still needs a recorded decision with usable inputs and an answer from its original options.

The lesson selector can also use a reading about a held lesson when the automatic check could establish neither answer. A lesson with a condition needs evidence about both its relevance and whether the condition arose. Mike keeps one case per lesson and turn, drops any reading displaced by a receipt and leaves the lesson's record of use unchanged. Earlier holds reconstructed from captured prompts have the same restrictions on testing.

### When a session outcome counts in the test

Each row in `decisions.learning_examples` identifies the item, question and source version. The matching row in `decisions.learning_sources` sets what the shared trainer may do with it.

| Setting | Use |
|---|---|
| `role = 'fit'` | A usable example can train a candidate. An event seen only in a narrow set of cases can still teach it. |
| `measured_outcome_version` matches the extractor version | The event can settle that particular live item in the automatic test. A change of version suspends that use until the new extractor is checked. |
| `whole_point` | The source can represent the range of questions asked at the point. A random blind check can count here. |

Where enough representative examples cover calibration and testing, mike compares on those. Otherwise, if the question has recent live traffic, the test covers every eligible live item in the test period for that point, variant and question. A case counts as a pair only when independent evidence settles it and both methods can be evaluated. A second calculation charges the candidate the largest error cost for every unpaired item. A switch on quality must pass both calculations. Unknowns never become training labels.

A registered source may yield few or no examples. A question with only indirect clues can still lack any paired evidence. Mike keeps the current method until the candidate clears all checks. The [prompt lesson selector](ARCHITECTURE.md#models-fitted-on-what-happened) has its own training and tests.

In `decisions.learning_runs`, `artifact_id` identifies a saved model. The columns `decision` and `reason` record the result of the run. On the live test, `metrics.live_test` breaks down the coverage.

| Field | Meaning |
|---|---|
| `eligible` and `paired` | All eligible items and the subset compared on a measured outcome |
| `example_ids` | The measured examples used in this comparison. Mike checks that their evidence still holds |
| `no_outcome` | No usable outcome for this item, including conflicts and unmatched evidence |
| `no_reference` | The current answer is missing or unconfirmed |
| `no_context` | Mike cannot reconstruct how the caller would use an answer |
| `worst_case` | Gain and uncertainty after charging for every unknown item. Its `veto` records when gaps could hide a forbidden mistake or an unacceptable loss on one answer |

An absent `live_test` can mean there was no candidate to compare or the run used representative examples. The [Decisions page](ARCHITECTURE.md#the-decisions-page) shows which models actually answered.

## Blind checks

A blind check is optional. It can settle a question that events leave open. The web app shows the case and hides mike's answer. The operator types an answer in a Claude Code session. The case never passes through Claude.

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

A held lesson can still apply to what a session does next. Mike can tell whether the session used it only when the lesson reached the session. A random draw sends some held lessons to measure that difference. Other decisions have different costs for letting a hold through.

| Point | What it holds | Share | Why |
|---|---|---|---|
| `lesson_supply` | a lesson | 5% | Jev held 715 lessons and kept 719 in the week to 25 Dec 2026, so about 36 more lessons a week go out. A month gives about 150 scored holds, which puts the right-rate within 6 points. A wrong one costs a few lines in one prompt. The draw is wider in sessions that a program runs, see below |
| `thread_pick` | a work thread's card | none | About 7 calls a week. No share under a half would score the holds within months |
| `fleet_wake_check` | a wake for a seat that has mail | none | It wakes a working seat for nothing, and the mail reaches the seat on its next turn in any case. The point has no records in the last 30 days |
| `fleet_stop_check` | a seat's stop, once | none | A stop let through ends a task with work undone. Its push-backs already get a label from what the seat did next (`next_stop_facts`) |
| `needs_operator` | a question on its way to the coordinator | none | The routing record alone leaves the author unknown. [Fleet examples](#what-fleets-teach) use messages linked to the question |

`turn_guard_precheck`, `verifier_precheck`, `note_gate`, `wake_recheck` and `rule_check` held things too and are gone. `fleet_commit_message` only adds a warning.

The separate `model_need` draw compares offering an already selected hint with staying quiet.
The action evidence includes calls completed before a supply even when the agent did not
repeat them. For a hint with no named action, the two arms can instead compare a completed
task's final check and later corrections. Evidence about an explicitly different assignment
stays with that role. The draw is excluded from rates for held lessons and selection training. The
[learning audit](IMPROVEMENT_LOOP.md#when-a-model-needs-fewer-reminders) reports its evidence.

**How lesson supply does it** (`crates/mike-lessons/src/reminders/supply_floor/let_through.rs`, `crates/mike-lessons/src/lesson_delivery/early_draw.rs`):

- `decision_labels.let_through_percent` sets the share, and `decision_labels.let_through_percent_programs` the share in sessions that a program runs: a fleet's seats, temet-work and mike's own jobs. A session started with `mike spawn` or in TemeT counts as a person's, because Dawid works in those himself. The draw depends on the session, its context and the lesson, so a lesson has one outcome per context: one that was let through can go out again there once its ten prompts are over.
- `decision_labels.let_through_early_per_thousand` (default 5) is the share for a lesson that nothing asked about because it matched the prompt too weakly. Only the three nearest ones take part, only while the prompt has room for another lesson, and as many are kept back for comparison as go out.
- `decisions.lesson_draws` has a row for each lesson that took part, sent or kept back, with its chance and where it was held: `model`, `learned` (the fitted selection) or `match`.
- `decisions.lesson_draw_outcomes` says what the session did after each of them, sent or kept back alike. `GET /api/supplied-items/figures?days=90` compares the groups in `receipts.held_lessons_compared`: each draw weighed by one over the chance of its group, the difference with a 95% interval over sessions, how many outcomes were lost, and `too_few_sessions` until both groups have 30. A lesson counts once in a context, with its first draw, because the dice are thrown once and only a lesson that is kept back is held again. Draws after a tool step have groups of their own (`after a tool step`) and a count of their own (`after_a_step`), and are in no number of the prompts. `holds_by_week` there is the weekly share of holds that were right (#714).
- It applies to the lessons a client asks for with a prompt, which is all but one or two calls a week. Lessons from a recall and an agent's own lessons are not recorded as supplies, so they could not be scored.
- In a person's session, a lesson tied to a situation is let through only when the decision model says its situation has come up. In a program's session every held lesson can be picked. Without that, most holds could never be scored: from 25 December 2026, 20:46 UTC to 26 December, 12:15 UTC there were 459 holds, 94 could be drawn, and 2 were.
- A print session gets no verdict on use. It keeps the narrower draw.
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
