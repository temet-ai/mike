# Editor attribution replay

This checks whether recent file activity can predict which session edited a file in a known project on a known machine. It hides the current direct edit and its author until scoring. It measures a separate population from shell commands, merges and ambiguous changes in the live watcher. Keep direct receipts as authoritative evidence in production.

Run from this directory on a capture host with Python 3.11 or newer and NumPy. Use an authorised project path as Mike records it. The snapshot contains session and family identifiers, times and hashed paths. Keep it private and outside the repository.

```sh
python -m unittest test_edit_replay
private_dir=$(mktemp -d)
python edit_cohort.py "$project" "$start_utc" "$end_utc" "$private_dir/edits.json"
OPENBLAS_NUM_THREADS=1 python edit_replay.py "$private_dir/edits.json" "$test_from_utc"
```

Use ISO timestamps with explicit offsets. Pick the time split before running the comparison. The cohort excludes reserved families and callers with no trusted result clock. The model can use only acknowledged file operations from the preceding ten minutes, from the same project and machine. It sees anonymous candidate features. An absent author has a separate target. With no prior candidates, the case counts only in the coverage denominator.

The initial training group uses the older half by time with later families removed. The next fit uses all available training groups. Compare both on the same later cases against recency and against exact path then folder then recency. The report includes paired differences with 95% intervals from 5,000 resamples of the test families. The comparison leaves live routing unchanged. Keep the snapshot digest with results because retention and late receipts can change a later export.

## Exercise the production trainer on the same snapshot

From the repository root, use the same private directory and save the aggregate report there.

```sh
set -o pipefail
python scripts/decisions/edit_inputs.py "$private_dir/edits.json" |
    scripts/cx run -p mike-base --example decision_replay > "$private_dir/trainer.json"
```

This run uses the real fitting, calibration and decision functions. It has no database handle or activation path. Its rolling test and calibration windows follow the trainer's policy, so compare reports on the same windows only. Use the manifest and model digests to check repeated fits. The input export contains only times, family keys, numeric features and option indices. Keep it private.

## Blind checks

`blind-check` draws one of mike's decisions for the operator to judge without seeing what mike answered. It prints the number of the check and the address of its page, never the case. The skill `/blind-check` uses it in a Claude Code session. [`docs/DECISION_LABELS.md`](../../docs/DECISION_LABELS.md#blind-checks) says what counts as an answer.

```sh
scripts/decisions/blind-check status
scripts/decisions/blind-check draw directive
python -m unittest test_blind_check
```

## Observations from sessions

`observe` lets a session record what a finished turn shows about a decision, or about any question of its own, and count it later. [Its guide](observing/README.md) has the commands and the file it reads.

```sh
scripts/decisions/observe sample lesson_supply turn_judge --random 5 --limit 20
scripts/decisions/observe audit --sample all
scripts/decisions/observe queue lesson_supply
scripts/decisions/observe stats --by point,target
python -m unittest test_observe
```

## Compare methods as new sessions arrive

The hourly language worker also runs these offline studies. Each has a
separate evidence check and cannot change which model answers a live question.

- [Numeric comparisons and production word features](challengers/README.md)
- [Verified word sequences and stored vectors](language/FAST_READER.md)
- [Lesson selection at a fixed number of lessons](lesson_pairs/README.md)
- [Resuming an interrupted language fit](language/RESUME.md)

## Check a fitted language reader against Mike's decisions

Use the [local language worker](language/README.md) to compare readers. Take the artifact digest from the result and keep the local model directory in `QWEN_BASE`. Run this from the repository root on the machine that holds the artifact.

```sh
set -o pipefail
python3 -B scripts/decisions/language/handoff.py "$digest" --base "$QWEN_BASE" |
    scripts/cx run -p mike-base --example reader_handoff -- "$digest"
```

Keep the pipe private. It carries the scores and the evidence needed to check them. The report contains aggregate counts. The exporter checks the weights and current evidence in the same way as the worker. The Rust command checks that the artifact, question, settings and examples still match, then applies Mike's answer thresholds and cost of mistakes. An unanswered case falls back to the recorded answer if one exists. A missing comparison counts separately.

Read `compared` for paired results on representative examples. In this report `compared_on_part_of_the_point` covers sources that can settle a narrower question. For example, a receipt can establish whether a particular check ran. The test can still lack evidence for cases with no receipt. `additional_holds` lists reasons to retain the current method. An unknown live switch appears as `enabled: null`. The command always leaves the current method in place. It cannot establish live latency, delivery or recovery from a bad replacement.
