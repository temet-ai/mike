---
title: What project consolidation and project reviews did on every machine
status: done
created: 2026-12-25
updated: 2026-12-25
summary: Figures for lesson consolidation per project (#799) and project lesson reviews (#800) over #800's first seven days, 18 to 25 December 2026 UTC, beside the seven days before. The count targets that could be tested were met; the reworded lessons were used 1 of the 20 times they were judged and missed theirs.
---

# What project consolidation and project reviews did on every machine

This is the record posted on [#780](https://github.com/temet-ai/mike/issues/780#issuecomment-8050795857).

In the seven days after #800 the count targets of #799 and #800 were met, except that one could not be tested because no expiry run took place. The lessons that project reviews reworded missed their target. Counting each new text once per session, they were judged 20 times and used once, where more than 10% should have been used. That is now #997, with its cause.

Lessons that are seldom used also went out far less often, 15 times in the seven days against 913 in the seven days before #800. Most of that is not the work of the reviews: 874 of the 913 went to TemeT's stage sessions, and mike recorded only 24 of those in the later week, after 1,449 the week before.

The figures come from [`docs/measurements/project-work.sql`](https://github.com/temet-ai/mike/blob/main/docs/measurements/project-work.sql), run read-only on 25 December 2026 at 00:16 UTC. #799 is the lesson consolidation per project, and #800 is the project review, which reads what became of each lesson and rewords those that keep reaching sessions they do not fit.

## Windows

| Window | Start (UTC) | End (UTC) |
|---|---|---|
| #799's day | 2026-12-19 17:00:52 | 2026-12-20 17:00:52 |
| Seven days before #800 | 2026-12-10 22:09:04 | 2026-12-17 22:09:04 |
| #800's seven days | 2026-12-18 00:00:00 | 2026-12-25 00:00:00 |

#799's day was posted in [the comment of 20 December](https://github.com/temet-ai/mike/issues/780#issuecomment-7891971793), and its figures are repeated from there. #800's seven days are the first in which no machine ran a build without it.

## Machines and builds

Machines are numbered as the script numbers them. Times are UTC, on 17 December for the first builds.

| Machine | First build with #799 | First build with #800 |
|---|---|---|
| 1 | 37a8b9e4968e, 11:13:24 | 741e965c0f16, 22:59:17 |
| 2 | 37a8b9e4968e, 11:12:50 | 741e965c0f16, 22:58:46 |
| 3 | 37a8b9e4968e, 11:13:10 | 741e965c0f16, 22:59:05 |
| 4 | 37a8b9e4968e, 10:33:29 | 741e965c0f16, 22:09:04 |
| 5 | 37a8b9e4968e, 10:39:42 | 741e965c0f16, 22:15:31 |

In #799's day every machine started on d0dba24c5c12, moved to 3dda162a7afa on 20 December between 04:51 and 05:37, ended on it and ran for all 24.0 hours. In #800's seven days every machine started on 0048db191fdf and ended on 5a61b725412e:

| Machine | Different builds in the seven days | Hours run, of 168 | Hours run in the seven days before #800 |
|---|---|---|---|
| 1 | 29 | 168.0 | 168.0 |
| 2 | 30 | 166.3 | 149.9 |
| 3 | 29 | 168.0 | 168.0 |
| 4 | 34 | 161.1 | 148.9 |
| 5 | 34 | 167.8 | 167.7 |

Machine 4 was down on 18 December from 12:14 to 12:46 and on 19 December from 10:44 to 17:00. Machine 2 was down on 24 December from 06:28 to 08:06. The script's output below lists every build in order.

## Consolidation (#799)

| Figure | #799's day | #800's seven days | Seven days before #800 | Target |
|---|---|---|---|---|
| Session runs that recorded nothing | 0 of 2 | 0 of 25 | 34 of 57 | 0 |
| Nightly runs that recorded nothing | 0 of 2 | 0 of 91 | 5 of 11 | 0 |
| Expiry (`gc`) runs that recorded nothing | 0 of 0 | 0 of 0 | 0 of 0 | 0 |
| Promotions of a lesson that was already promoted | 0 of 3 | 0 of 38 | 0 of 126 | 0 |
| Upkeep runs for each nightly hour | 1 | 1 on each of 7 nights | 1 on 17 December, no such run before | 1 |

Since #799 a run that changes no lesson is not written, so the zeros for runs that recorded nothing are partly by design. No expiry run fell in any of the three windows, so that target is untested. The last 11 hours of the seven days before #800 already ran #799. In the 30 days to 17 December 32 of 739 promotions were repeats, so the 0 of 126 in the week before is not typical of the time before #799.

Minutes from recording a lesson to its first promotion:

| Lessons | Window | Count | Median | 95th percentile | Longest |
|---|---|---|---|---|---|
| Ordinary | #799's day | 1 | 5.0 | 5.0 | 5.0 |
| Ordinary | #800's seven days | 22 | 5.2 | 5.5 | 5.5 |
| Ordinary | Seven days before #800 | 113 | 3.3 | 5.2 | 5.3 |
| Rewritten, timed from the rewrite | #799's day | 2 | 2.0 | 2.0 | 2.0 |
| Rewritten, timed from the rewrite | #800's seven days | 16 | 4.0 | 5.0 | 5.0 |
| Rewritten, timed from the rewrite | Seven days before #800 | 13 | 1.8 | 58.7 | 143.4 |

## Project reviews (#800)

There were none before #800. In the seven days 8 of the 9 projects with a review record were reviewed, 37 times in all, and no review was made twice from the same request (target 0). They kept a lesson 283 times, set one aside to watch 50 times and reworded 40. The ninth project had 6 verdicts waiting, and a review starts at 20. No project was failing when the script ran.

The reviews took 37 answered calls to `claude/sonnet`, on average 7,073 tokens in and 2,159 out, with a 95th percentile of 23.8 seconds. Three more calls were refused by a rate limit. No cost was recorded for any of them.

### All rewordings

48 lessons were reworded by the end of the seven days, 8 of them in the two hours before they began.

| New texts | Count |
|---|---|
| Reworded | 48 |
| Given to a session | 15 |
| Judged | 14 |
| Times judged, each text counted once per session | 20 |
| Of those, used | 1 (5%) |

Counted the same way, the old texts had been used 75 of 3,164 times (2.4%) when the reviews reworded them. A new text misses the target when it was judged in 10 sessions or more, all rewordings together, and used in 10% of them or fewer. This is a miss, and #997 has the cause: the steps that choose lessons for a prompt do not ask whether the situation in a lesson's opening has come up, a new text starts without the record that would hold the old one back, and half of the 20 cases were lessons in the project's rules file, which every session reads.

### One rewording followed to its verdict

| Step | What happened | Where |
|---|---|---|
| Review | Version 1 of project 1's review, 17 December 22:09:32 | `state.actor_checkpoints` 30, `project_work_id` 1 |
| Decision | Reword lesson 3563, judged in 69 sessions, used in 1 and `not_applicable` in 68 | `memory.lesson_relations` 9174, `decided_by` `project_review` |
| New lesson | 4879 replaced 3563 | `memory.lessons` |
| Given | 18 December 06:59:48, for a prompt | `memory.supplied_items` 21481 |
| Session | 2cffced7-4182-407d-902c-199b1de20717 | `sessions.sessions` |
| Verdict | `not_applicable`, 18 December 10:25:02 | `memory.supplied_item_verdicts` 21481 |
| Next review of the new text | Version 5 kept it on 18 December at 21:21, after that one verdict | `state.actor_checkpoints` 179 |

Lesson 4879 was given to four more sessions. Three of them were judged, all `not_applicable`, and version 11 set it aside to watch on 24 December. The review's reason for the rewording was that 68 of 69 sessions did not fit, and the new text has not changed that so far.

The script's last table names another rewording, 3808 to 4930. It takes only rewordings decided inside the window, and this one was decided two hours before.

The one new text that was used is lesson 4878, which replaced 3301 in the same review (relation 9173). It was given to session 4b25a322-0718-4bff-aba2-3b02fbe3ac60 on 22 December (item 21904) and judged `used`, and version 10 kept it.

## How often a seldom used lesson was given

This counts lessons that met #800's rule when the window started: judged in at least 10 sessions of their own project in the 14 days before, and used in 10% of them or fewer. Lessons written by the operator are left out. It counts the times they were given to their own project's sessions during the window.

| | Seven days before #800 | #800's seven days |
|---|---|---|
| Seldom used lessons at the start | 50 | 39 |
| Of those, reworded by a review before the end | 0 | 22 |
| Times given, reworded lessons (old text) | – | 7 |
| Times given, the others | 913 | 8 |
| Times every other lesson was given | 1,706 | 440 |

The 440 include 24 times that a new text was given. On 16 December the figure was read as 5,025 times for 69 lessons. That was over 14 days and with a different query, so it does not compare with either column.

The fall is not a measure of the reviews. The lessons no review touched fell as well, to 8 times, and the sessions changed. TemeT starts stage sessions for the steps of its work. mike recorded 1,449 that began in the week before and 24 in the seven days. Split by the kind of session that was given the lesson:

| Given to | Lessons | Seven days before #800 | #800's seven days |
|---|---|---|---|
| Stage sessions | Seldom used | 874 | 0 |
| Stage sessions | Every other | 1,424 | 10 |
| All other sessions | Seldom used | 39 | 15 |
| All other sessions | Every other | 282 | 430 |

Outside stage sessions the seldom used lessons went from 39 of 321 (12%) to 15 of 445 (3%). The reviews may have a part in that, since a reworded lesson's old text is no longer given. Other changes to how lessons are given reached every machine in the same days:

- On 22 December the change for #729 wrote the project's rules file into linked worktrees, and the change for #705 began to compare a session with the ones a lesson was used in before.
- On 23 December, between 09:16 and 10:43 UTC, three more went out. Since the change for #736 a lesson that is unlikely to be used is not given. Since #737's, a lesson can come again after ten prompts, where before it was given once. Since #764's, a shared lesson is left out on a machine where one of the user's own rules already says it.

The first column was higher when it was read on 23 December: 938 times for 63 lessons, against 913 for 50 now. The list of lessons for the second column shrinks in the same way, from 50 on 23 December to 39. mike is judging older verdicts again with a newer question, 500 to 1,000 a day, and each one gets a new time. The rule then no longer finds it in the 14 days before the window. A later run of the script will probably give lower figures again.

## Output of the script

<details>
<summary>#800's seven days, 18 December 00:00:00 to 25 December 00:00:00 UTC</summary>

```text
window_start      |       window_end       |           taken_at
------------------------+------------------------+-------------------------------
 2026-12-18 00:00:00+00 | 2026-12-25 00:00:00+00 | 2026-12-25 00:16:51.981932+00
(1 row)

 machine | boots |                                                                                                                                                                                                                                                    builds                                                                                                                                                                                                                                                     |          first_boot           |           last_seen           | hours | covered
---------+-------+---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------+-------------------------------+-------------------------------+-------+---------
       1 |    29 | 0048db191fdf 6baac450bb43 d0dba24c5c12 3dda162a7afa 42ece07cb523 eec9908c1708 06a26b502be8 79caeb418b28 8c4dbadaf3bb a0e9d00536a0 2e96015a7d33 f6dbecc35a62 b6b84e6b3083 3623cb6cb5f5 a6068041d420 4be9994250de a4de7b7572a9 17dc684eebfc a3ed4d12dcd2 09fe5554049b ace433c3f39b 077c6a1159f3 a013f17ae61c 17335c79401e b1c498ca0b1a f3538c5844c7 926419c76a8c 7d5a3948c10c 5a61b725412e                                                                                                                      | 2026-12-17 23:20:47.978583+00 | 2026-12-25 00:16:39.316839+00 | 168.0 | t
       2 |    31 | 0048db191fdf 6baac450bb43 d0dba24c5c12 3dda162a7afa 42ece07cb523 eec9908c1708 06a26b502be8 79caeb418b28 8c4dbadaf3bb a0e9d00536a0 2e96015a7d33 f6dbecc35a62 b6b84e6b3083 3623cb6cb5f5 a6068041d420 4be9994250de a4de7b7572a9 17dc684eebfc a3ed4d12dcd2 09fe5554049b ace433c3f39b a7c44cdbcc3e 077c6a1159f3 a013f17ae61c 17335c79401e b1c498ca0b1a f3538c5844c7 926419c76a8c 7d5a3948c10c 5a61b725412e 5a61b725412e                                                                                            | 2026-12-17 23:20:14.957339+00 | 2026-12-25 00:16:44.437888+00 | 166.3 | f
       3 |    29 | 0048db191fdf 6baac450bb43 d0dba24c5c12 3dda162a7afa 42ece07cb523 eec9908c1708 06a26b502be8 79caeb418b28 8c4dbadaf3bb a0e9d00536a0 2e96015a7d33 f6dbecc35a62 b6b84e6b3083 3623cb6cb5f5 a6068041d420 4be9994250de a4de7b7572a9 17dc684eebfc a3ed4d12dcd2 09fe5554049b ace433c3f39b 077c6a1159f3 a013f17ae61c 17335c79401e b1c498ca0b1a f3538c5844c7 926419c76a8c 7d5a3948c10c 5a61b725412e                                                                                                                      | 2026-12-17 23:20:34.252586+00 | 2026-12-25 00:16:25.796447+00 | 168.0 | t
       4 |    38 | 0048db191fdf 6baac450bb43 6baac450bb43 6baac450bb43 6baac450bb43 d0dba24c5c12 d0dba24c5c12 3dda162a7afa 42ece07cb523 eec9908c1708 06a26b502be8 1a6eb1b194c1 557bd2cc6dee e00a94d63305 8c4dbadaf3bb a0e9d00536a0 2e96015a7d33 f6dbecc35a62 b6b84e6b3083 3623cb6cb5f5 a6068041d420 4be9994250de a4de7b7572a9 17dc684eebfc a3ed4d12dcd2 09fe5554049b dc927f62c1e3 ace433c3f39b a7c44cdbcc3e 077c6a1159f3 a013f17ae61c c1a9683d4024 7f8fc9e2517a b1c498ca0b1a f3538c5844c7 926419c76a8c 7d5a3948c10c 5a61b725412e | 2026-12-17 23:00:38.619786+00 | 2026-12-25 00:16:08.099496+00 | 161.1 | f
       5 |    36 | 0048db191fdf 6baac450bb43 d0dba24c5c12 3dda162a7afa 42ece07cb523 eec9908c1708 06a26b502be8 1a6eb1b194c1 557bd2cc6dee e090583aca68 8c4dbadaf3bb a0e9d00536a0 2e96015a7d33 f6dbecc35a62 b6b84e6b3083 3623cb6cb5f5 a6068041d420 4be9994250de a4de7b7572a9 17dc684eebfc a3ed4d12dcd2 09fe5554049b dc927f62c1e3 ace433c3f39b a7c44cdbcc3e 077c6a1159f3 a013f17ae61c a013f17ae61c c1a9683d4024 7f8fc9e2517a b1c498ca0b1a f3538c5844c7 f3538c5844c7 926419c76a8c 7d5a3948c10c 5a61b725412e                           | 2026-12-17 23:01:05.40911+00  | 2026-12-25 00:16:40.795027+00 | 167.8 | t
(5 rows)

  kind   | runs | without_action
---------+------+----------------
 gc      |    0 |              0
 nightly |   91 |              0
 session |   25 |              0
(3 rows)

 promotions | lessons | repeats
------------+---------+---------
         38 |      38 |       0
(1 row)

         cutoff         | upkeep_runs |  status   |          started_at           |          finished_at
------------------------+-------------+-----------+-------------------------------+-------------------------------
 2026-12-18 01:00:00+00 |           1 | completed | 2026-12-18 01:00:08.963264+00 | 2026-12-18 01:00:08.970773+00
 2026-12-19 01:00:00+00 |           1 | completed | 2026-12-19 01:00:04.56829+00  | 2026-12-19 01:00:04.584074+00
 2026-12-20 01:00:00+00 |           1 | completed | 2026-12-20 01:00:01.715837+00 | 2026-12-20 01:00:01.73072+00
 2026-12-21 01:00:00+00 |           1 | completed | 2026-12-21 01:00:11.604607+00 | 2026-12-21 01:00:11.609744+00
 2026-12-22 01:00:00+00 |           1 | completed | 2026-12-22 01:00:13.49024+00  | 2026-12-22 01:00:13.493625+00
 2026-12-23 01:00:00+00 |           1 | completed | 2026-12-23 01:00:23.701558+00 | 2026-12-23 01:00:23.703465+00
 2026-12-24 01:00:00+00 |           1 | completed | 2026-12-24 01:00:26.694057+00 | 2026-12-24 01:00:26.696477+00
(7 rows)

  lessons  | count | p50_minutes | p95_minutes | longest_minutes
-----------+-------+-------------+-------------+-----------------
 ordinary  |    22 |         5.2 |         5.5 |             5.5
 rewritten |    16 |         4.0 |         5.0 |             5.0
(2 rows)

 lesson_id |          recorded_at          |          promoted_at          |        first_given_at        | sessions |             one_session
-----------+-------------------------------+-------------------------------+------------------------------+----------+--------------------------------------
      4890 | 2026-12-18 03:39:20.072138+00 | 2026-12-18 03:44:39.213003+00 | 2026-12-18 06:52:53.74784+00 |        4 | 2cffced7-4182-407d-902c-199b1de20717
(1 row)

      purpose       | projects | held | failing | waiting | refused_lessons | unanswered_lessons
--------------------+----------+------+---------+---------+-----------------+--------------------
 daily_to_long_term |       24 |    0 |       0 |       0 |               0 |                  0
 memory_review      |        9 |    0 |       0 |       0 |               0 |                  0
 raw_to_daily       |        9 |    0 |       0 |       0 |               0 |                  0
(3 rows)

 project | reviews | same_request | longest_body | kept | watched | reworded | verdicts_waiting | oldest_hours | failing
---------+---------+--------------+--------------+------+---------+----------+------------------+--------------+---------
       1 |       9 |            0 |         6377 |   88 |      11 |        8 |                9 |         26.6 | f
       2 |       9 |            0 |         5354 |   74 |      13 |       12 |               38 |          5.7 | f
       3 |       9 |            0 |         5846 |   54 |      13 |       15 |               29 |          2.4 | f
       5 |       3 |            0 |         1739 |    3 |       6 |        2 |               17 |         87.2 | f
       6 |       3 |            0 |         1080 |    0 |       4 |        2 |                0 |              | f
       8 |       2 |            0 |         2946 |   32 |       1 |        1 |               32 |         15.2 | f
       7 |       1 |            0 |         3313 |   19 |       0 |        0 |               17 |         40.1 | f
       9 |       1 |            0 |         1872 |   13 |       2 |        0 |               10 |         20.1 | f
       4 |       0 |            0 |              |      |         |          |                6 |        170.0 | f
(9 rows)

     model     |   outcome    | calls | input_tokens | output_tokens | all_input_tokens | p95_seconds | cost_usd | without_cost
---------------+--------------+-------+--------------+---------------+------------------+-------------+----------+--------------
 claude/sonnet | ok           |    37 |         7073 |          2159 |           261692 |        23.8 |          |           37
 claude/sonnet | refused_rate |     3 |              |               |                  |         2.2 |          |            3
(2 rows)

              lessons              | count | times_given | sessions
-----------------------------------+-------+-------------+----------
 every other lesson                |   221 |         440 |      105
 little used, not reworded         |    17 |           8 |        6
 little used, reworded by a review |    22 |           7 |        5
(3 rows)

 rewordings | given | judged | judged_sessions | used_in
------------+-------+--------+-----------------+---------
         48 |    15 |     14 |              20 |       1
(1 row)

 old_lesson | new_lesson |          decided_at           | sessions_judged | used_in |            first_session             |  its_verdict   |           judged_at
------------+------------+-------------------------------+-----------------+---------+--------------------------------------+----------------+-------------------------------
       3808 |       4930 | 2026-12-19 00:50:54.977953+00 |               2 |       0 | 726a2ff9-d0e9-4544-86f3-88c3a9493935 | not_applicable | 2026-12-21 09:07:44.190695+00
(1 row)
```

</details>

<details>
<summary>The seven days before #800, 10 December 22:09:04 to 17 December 22:09:04 UTC</summary>

```text
window_start      |       window_end       |          taken_at
------------------------+------------------------+-----------------------------
 2026-12-10 22:09:04+00 | 2026-12-17 22:09:04+00 | 2026-12-25 00:16:52.6057+00
(1 row)

 machine | boots |                                                                                                                                                                                                                    builds                                                                                                                                                                                                                    |          first_boot           |           last_seen           | hours | covered
---------+-------+----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------+-------------------------------+-------------------------------+-------+---------
       1 |    31 | dc3bb6b4ffd0 b357bfc01e99 03d103eea4aa 969e04ba9f4f 6a53549fb24b accf6229ea49 b13fb2e22344 1cc082cba804 794644d049d9 825393a68377 a981fcec0073 350bfc900778 e06737cb8a0f 462416e61238 790b1f634f1b 8f768f0e53cb 88f03b77a86f 8abf24751699 ddb2c3cc45b8 b41c37107144 b41c37107144 f8726ddc47d4 8b21b76c5ec8 7cb3632e54ff 7cb3632e54ff c7b0c995aa62 37a8b9e4968e 3ae283aaf526 d3b0e04e0eec d3b0e04e0eec 558f4c09f3a8                           | 2026-12-10 20:45:19.816566+00 | 2026-12-17 22:59:15.809045+00 | 168.0 | f
       2 |    30 | dc3bb6b4ffd0 b357bfc01e99 03d103eea4aa 969e04ba9f4f 6a53549fb24b accf6229ea49 b13fb2e22344 1cc082cba804 794644d049d9 825393a68377 a981fcec0073 350bfc900778 e06737cb8a0f 462416e61238 790b1f634f1b 8f768f0e53cb 8f768f0e53cb 88f03b77a86f 8abf24751699 f6b8b3d3c539 ddb2c3cc45b8 b41c37107144 f8726ddc47d4 8b21b76c5ec8 7cb3632e54ff c7b0c995aa62 37a8b9e4968e 3ae283aaf526 d3b0e04e0eec 558f4c09f3a8                                        | 2026-12-10 20:44:50.081309+00 | 2026-12-17 22:58:45.459939+00 | 149.9 | f
       3 |    29 | dc3bb6b4ffd0 b357bfc01e99 03d103eea4aa 969e04ba9f4f 6a53549fb24b accf6229ea49 b13fb2e22344 1cc082cba804 794644d049d9 825393a68377 a981fcec0073 350bfc900778 e06737cb8a0f 462416e61238 790b1f634f1b 8f768f0e53cb 88f03b77a86f 8abf24751699 f6b8b3d3c539 ddb2c3cc45b8 b41c37107144 f8726ddc47d4 8b21b76c5ec8 7cb3632e54ff c7b0c995aa62 37a8b9e4968e 3ae283aaf526 d3b0e04e0eec 558f4c09f3a8                                                     | 2026-12-10 20:45:08.316108+00 | 2026-12-17 22:59:04.8729+00   | 168.0 | f
       4 |    33 | b357bfc01e99 6a53549fb24b accf6229ea49 b13fb2e22344 6f5dba747493 1cc082cba804 794644d049d9 825393a68377 a981fcec0073 a981fcec0073 a981fcec0073 a981fcec0073 350bfc900778 e06737cb8a0f 4c30b358f422 462416e61238 790b1f634f1b 8f768f0e53cb 8f768f0e53cb 8f768f0e53cb 2d27a8a118a1 88f03b77a86f 8abf24751699 c22cef98f51c b41c37107144 f8726ddc47d4 8b21b76c5ec8 7cb3632e54ff c7b0c995aa62 37a8b9e4968e 3ae283aaf526 d3b0e04e0eec 558f4c09f3a8 | 2026-12-10 21:46:18.879328+00 | 2026-12-17 22:09:02.646553+00 | 148.9 | f
       5 |    33 | b357bfc01e99 6a53549fb24b accf6229ea49 b13fb2e22344 1cc082cba804 794644d049d9 825393a68377 a981fcec0073 350bfc900778 e06737cb8a0f 4c30b358f422 462416e61238 790b1f634f1b 8f768f0e53cb 8f768f0e53cb ce071ba9c4e1 2d27a8a118a1 88f03b77a86f 88f03b77a86f 88f03b77a86f 88f03b77a86f 88f03b77a86f 88f03b77a86f 88f03b77a86f 88f03b77a86f f8726ddc47d4 8b21b76c5ec8 7cb3632e54ff c7b0c995aa62 37a8b9e4968e 3ae283aaf526 d3b0e04e0eec 558f4c09f3a8 | 2026-12-10 21:52:04.039123+00 | 2026-12-17 22:15:27.43197+00  | 167.7 | f
(5 rows)

  kind   | runs | without_action
---------+------+----------------
 gc      |    0 |              0
 nightly |   11 |              5
 session |   57 |             34
(3 rows)

 promotions | lessons | repeats
------------+---------+---------
        126 |     126 |       0
(1 row)

         cutoff         | upkeep_runs |  status   |          started_at           |          finished_at
------------------------+-------------+-----------+-------------------------------+-------------------------------
 2026-12-17 01:00:00+00 |           1 | completed | 2026-12-17 10:33:30.669394+00 | 2026-12-17 10:33:30.890734+00
(1 row)

  lessons  | count | p50_minutes | p95_minutes | longest_minutes
-----------+-------+-------------+-------------+-----------------
 ordinary  |   113 |         3.3 |         5.2 |             5.3
 rewritten |    13 |         1.8 |        58.7 |           143.4
(2 rows)

 lesson_id |          recorded_at          |          promoted_at          |        first_given_at         | sessions |             one_session
-----------+-------------------------------+-------------------------------+-------------------------------+----------+--------------------------------------
      4509 | 2026-12-11 10:35:33.423321+00 | 2026-12-11 10:40:35.099511+00 | 2026-12-14 09:23:16.519142+00 |       18 | 1433e942-5f60-420a-9a5e-85519adb1dfc
(1 row)

      purpose       | projects | held | failing | waiting | refused_lessons | unanswered_lessons
--------------------+----------+------+---------+---------+-----------------+--------------------
 daily_to_long_term |       24 |    0 |       0 |       0 |               0 |                  0
 memory_review      |        9 |    0 |       0 |       0 |               0 |                  0
 raw_to_daily       |        9 |    0 |       0 |       0 |               0 |                  0
(3 rows)

 project | reviews | same_request | longest_body | kept | watched | reworded | verdicts_waiting | oldest_hours | failing
---------+---------+--------------+--------------+------+---------+----------+------------------+--------------+---------
       1 |       0 |            0 |              |      |         |          |                9 |         26.6 | f
       2 |       0 |            0 |              |      |         |          |               38 |          5.7 | f
       3 |       0 |            0 |              |      |         |          |               29 |          2.4 | f
       4 |       0 |            0 |              |      |         |          |                6 |        170.0 | f
       5 |       0 |            0 |              |      |         |          |               17 |         87.2 | f
       6 |       0 |            0 |              |      |         |          |                0 |              | f
       7 |       0 |            0 |              |      |         |          |               17 |         40.1 | f
       8 |       0 |            0 |              |      |         |          |               32 |         15.2 | f
       9 |       0 |            0 |              |      |         |          |               10 |         20.1 | f
(9 rows)

 model | outcome | calls | input_tokens | output_tokens | all_input_tokens | p95_seconds | cost_usd | without_cost
-------+---------+-------+--------------+---------------+------------------+-------------+----------+--------------
(0 rows)

          lessons          | count | times_given | sessions
---------------------------+-------+-------------+----------
 every other lesson        |   198 |        1706 |      995
 little used, not reworded |    50 |         913 |      797
(2 rows)

 rewordings | given | judged | judged_sessions | used_in
------------+-------+--------+-----------------+---------
          0 |     0 |      0 |               0 |       0
(1 row)

 old_lesson | new_lesson | decided_at | sessions_judged | used_in | first_session | its_verdict | judged_at
------------+------------+------------+-----------------+---------+---------------+-------------+-----------
(0 rows)
```

</details>
