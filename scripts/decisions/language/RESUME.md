# Resuming an interrupted CPU comparison

The scheduled language worker and a manual sweep with `worker.py --run-on`
keep progress locally. A direct `replay.py` command leaves this area alone.
The worker checks the pause file and the existing service and resource limits
between examples and at transformer layers during long examples.

Run `worker.py --history` with the same reader settings. The `checkpoint` field
of an attempted fit lists the number of rows in each stage, how many it reused
when it started and how many it finished including those it reused.

| Stage | Where the next attempt starts |
|---|---|
| `frozen` | First example without a completed final hidden vector |
| `train` | First example after the last completed LoRA optimizer update |
| `tuned` | First calibration or test example without a completed final hidden vector |

An unfinished optimizer batch runs again. The worker restores the adapter,
classifier, optimizer moments and random generator after recreating the same
training order. It always checks the pinned base, reconstructs the admissible
examples, verifies their sources and tokenizes them before reading a checkpoint.
Changing the manifest, evidence, selection, reader code, base, tokenization or
training settings starts fresh. A newer run can supersede an unfinished one.
The time limit applies to each attempt.

## What stays on disk

Treat the temporary vectors as private data. Under
`$XDG_STATE_HOME/mike/language/resume` (default
`~/.local/state/mike/language/resume`), the worker writes tensors in safetensors
format with a checksum bound to the recipe and stage. Private directories
use mode 0700 and files use 0600. Filenames use digests and stage positions.
Prompts, token IDs, labels and source identifiers do not go into these files.
The worker replaces a file atomically and verifies its checksum before loading.
Checkpoint files cannot be opened as Mike model artifacts or handed off.

The worker removes the temporary state when a fit completes. A benchmark on
verified text retains only measurements and its existing selection record.
Each sweep checks pending runs and removes superseded or changed evidence.
If the database cannot answer, progress waits for a fresh check. The next sweep
removes scratch data after 24 hours without progress. At most four comparisons
can retain progress, with up to 8,192 rows per pass and 4,096 components per
vector. Each file is limited to a 96 MiB payload. If scheduling is disabled,
cleanup resumes when the worker next runs.

## Reproduce the interruption checks

With the language worker's Python environment, run from the checkout root.

```sh
cd scripts/decisions/language
python3 -B -m unittest test_resume
```

The tests interrupt a tiny local model in all three stages and compare its
weights, probabilities and scores with a continuous fit. They also exercise
withdrawal, supersession, stale data, corruption, pause and file permissions.
They use temporary directories and invented examples.
