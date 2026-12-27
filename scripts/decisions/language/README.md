# Comparing local readers for lessons, turns and corrections

`replay.py` reads one row of `decisions.learning_runs`. Its point, question version,
axis, training, calibration and test IDs come from the same refit as the small
model in Mike. The comparison runs locally. It cannot activate a model or
write to the database.

From the repository root, check eligibility with Python 3.12 and the local
capture database. Use the run ID from Mike's decisions view.

```sh
python3 -B scripts/decisions/language/replay.py "$RUN_ID"
```

The result lists missing text and vectors, examples and independent groups by
partition, and the remaining support needed under that run's policy. An
unavailable comparison exits with status 2. A successful check is provisional
until the tokenizer has rejected any examples over the budget.

For a fit, use a local Python 3.12 environment with PyTorch 2.14.1, Transformers
5.27.0 and Safetensors 0.8.0. Set `QWEN_BASE` to the clean local
Qwen3-4B-Instruct-2507 directory.
`qwen3.sha256` pins the tokenizer, config and all three original weight files.
The command checks every file, runs offline on one CPU thread with CUDA hidden,
and keeps at least 4 GiB of memory in reserve. It checks the time and memory
budgets between examples. Creating the pause file stops a run at the next
check. The output contains aggregate measurements and the local artifact
digest. Role spans stay in memory.

```sh
python3 -B scripts/decisions/language/replay.py "$RUN_ID" \
    --base "$QWEN_BASE" --seconds 14400 --pause-file "$HOME/.pause-decider-fit"
```

## What goes into a comparison

- The receipt axes are `check_happened` and `shipment_happened`. They use
  `turn_receipts_v1`. For questions left open by a receipt, the newest
  `turn_outcomes_v1` observation must still settle the label. The report
  shows these test cases separately under `test_apart`. Indirect evidence
  and session observations can teach the reader only in training.
  A reviewer cannot establish an independent test outcome. A uniform draw (`blind_check`) can contribute to every
  partition. A deliberately difficult case (`blind_check_hard`) can contribute
  to training only. Each proof must still stand and match the checked item,
  sampling method, answer and timestamp.
  Each variant and axis has its own fit. Existing gold families, test-only
  reviews, old versions, conflicts and withdrawals stay out.
- Lesson selection uses `lesson_receipt` for applicability and use. It sees
  the original turn request and the supplied lesson revision. The later
  situation judgement uses `lesson_applied` or a blind check with the visible answer as well.
  The test-only action label cannot train it. Drawn and natural supplies have
  separate scores and the report shows sensitivity to the weight cap. These
  comparisons cover supplied lessons only. They cannot establish lift over
  withheld controls.
- Mike's own lesson selector also learns from receipts that these readers cannot
  use, such as a supply on a task notification or of a lesson that has since been
  retired. The view `decisions.lesson_comparison_scope` holds the rule for both
  sides. A turn assembled after supply can qualify if the original start
  request arrived in time, the prompt matches exactly and the turn was
  present by the time the example was recorded. It has one row per receipt example, with the first check it fails as
  `reason`, or NULL when a comparison may use it. The trainer leaves the others
  out before it draws the partitions, and the manifest query asks the view again
  when it reads the text. An example that became ineligible in between invalidates
  the run, like any other change.
- Turn receipts carry a digest of the dialogue. Mike rebuilds the complete
  exchange from its original requests and responses and compares the digest
  before any text leaves Postgres. For reviewed decisions it checks the
  saved input against those sources and the operator's independent reply.
  A stop includes the full request and closing answer. A reply also includes
  the next message and the last intervening final answer in the exchange.
  Both readers retain the earlier request and the answer before the current
  request when supplied.
  They omit commentary, intermediate tool messages and the receipts used to
  label facts. Missing roles, possible secrets and inputs over 3,500 tokens
  are counted and omitted. Historical snapshots exactly at an old character
  limit are omitted because the capture cannot establish completeness.
- Before a fit, a replay or reuse of a local model, Mike checks the example's
  origins, the project, session, author, request, final answer and any
  neighbouring turns in the input. Lesson examples also require the supplied
  revision and the original exposure and action or situation receipt where
  that receipt is the label. An exclusion, changed reply link, withdrawn
  review or missing source invalidates the run. Wait for a fresh training
  manifest. Removing one example would change the comparison.
- The vector reader averages the stored chunks of each role, normalizes each
  mean, then concatenates them. It requires the same text, a single embedding
  model and vectors known by decision time. The turn vectors cover the
  request, closing answer and next message. The extra dialogue is available
  to the text readers. The default is `embeddinggemma`.
  Run separately with `--reconstruct-vectors` to include later calculations
  on identical frozen text. The report counts those cases separately.
- When matching covers enough examples, all readers use that intersection.
  Otherwise the report names the missing support and compares the two language
  readers on the eligible text alone. If that cohort is also insufficient,
  no training starts.
- The stored vectors and the final frozen hidden state each get a regularized
  linear classifier. A one-pass refit updates a copy of the frozen classifier
  and rank-16 LoRA weights on the query and value projections. Calibration
  selects the temperature. Half-history and full-history curves use calibration
  scores and include entire session families.

### When some text cannot be verified

The direct comparison needs the verified text of every example in the run. A
turn receipt can lose that for good. When the request was short, the decision
also read the answer before it. If a machine opened that earlier turn, the rules
above do not allow its text, and new data will not change this. The direct
comparison then refuses the run. Handoffs and saved models keep that rule.

`verified.py` makes a separate benchmark, `turn-facts-verified-2`, from the
examples of such a run whose text was verified. It covers `check_happened` and
`shipment_happened` only. To see what it would use, without a fit, run:

```sh
python3 -B scripts/decisions/language/replay.py "$RUN_ID" --verified-only
```

- `text_not_verified` in the report counts the examples left out of each
  partition, by reason. One example can have several reasons. Examples left out
  later, for a possible secret, clipped text or the token limit, are counted by
  partition in `omissions` and `over_token_limit_by_part`.
- The partitions are those of the run. Every example must still count, with its
  proof, cutoff and group intact, including the ones left out. One that was
  withdrawn, reserved, disputed or revised refuses the whole benchmark.
- Postgres rebuilds each left-out dialogue and compares it with the digest from
  the decision. A changed dialogue refuses the benchmark, and so does a reason
  that `STRUCTURAL` in `verified.py` does not list. The query returns the reasons
  and the example's metadata. The text and the label stay in Postgres.
- The first fit freezes the selection for that manifest in a private local file.
  The file holds example IDs and digests. Every later fit on the manifest must
  find the same selection, text, labels and reasons. The evidence is read again
  before the base is loaded, every ten minutes during the fit and at the end.
- The benchmark compares the frozen reader, the tuned reader and the most common
  training answer on the same examples. Recorded answers came from other models
  and stored vectors may not cover every example, so neither takes part.
- Only measurements survive a completed benchmark. Temporary
  [checkpoints](RESUME.md) allow the scheduled worker to resume a fit.
  A benchmark cannot be handed off, used by
  `predict.py` or activated. Its scores describe the verified examples only. They
  say nothing about short requests that followed a machine's turn.
- To decide when to fit again, the worker counts new training families after
  text and token checks. Their digests stay in the private history. The queue
  that waited longer gets the first chance to run. A failing direct comparison
  cannot hold up all the benchmarks.

Test output includes coverage, accuracy, log loss, confidence bins, paired
wins and losses, lost cases by class and a 95% session-family bootstrap interval.
Recorded answers and earlier local replays have separate comparisons by model
revision. A missing answer has no paired score. Changing the evidence during a fit invalidates the result. A second run
on the same test IDs is a repeat measurement of that benchmark.

## Which reader can answer in Mike

Mike fits a compact head over its existing turn features and the first 128
normalized components of each eligible EmbeddingGemma vector. Background
turn judgements, corrections and lesson situation verdicts can use it. For
each role, the stored chunks must match the full input and have been embedded
by the decision cutoff. A missing required role sends that question back to
the usual answerer. No request waits for the encoder to run.

Read `metrics.context_reader` on the training run to see the required role,
training and calibration coverage, both calibration losses and which head
won. Selection only admits the candidate to the standard held-out, protected
answer and measured timing checks. Vector lookup has a 5 ms timeout. The call timer includes
input preparation as well as scoring. The shared model registry checks the digest and evidence,
records activation and can restore the previous reader.

## Saved models and local inference

A successful comparison saves its compact heads, rank-16 query and value
adapter and manifest under `$XDG_STATE_HOME/mike/language/artifacts/<digest>`.
The default state root is `~/.local/state`. The manifest pins the base,
evidence, code, class order, temperatures, question version and weight hashes.
The validation winner has the lowest calibration log loss. A tie favours
the cheaper reader. The test loss does not select a model.

The command below scores one later case in shadow. It reads a local JSON
object from standard input. Include the exact `point`, `variant`, `axis`,
`available_at` of the newest input, `decided_at` of the opportunity, and
`spans`. Use timestamps with UTC offsets. For lesson selection the span
keys are `prompt` and `lesson`. A situation verdict also needs
`assistant_turn_end`. A turn needs `operator_request` or `program_request`
and `assistant_turn_end`. For a reaction or correction include
`operator_next_message` or `program_next_message`, and for an interjection
also include `stage`. Preserve any `earlier_request`, `answer_before_the_request`
and, on reply questions, `assistant_last_message` from the exchange.

```sh
python3 -B scripts/decisions/language/predict.py "$ARTIFACT_DIGEST" \
    --base "$QWEN_BASE" --seconds 300 < "$CASE_FILE"
```

The default reader is the validation winner. Choose `--reader frozen`,
`--reader tuned` or `--reader stored` to inspect one reader. Stored heads
also need `vectors` keyed by `prompt`, `assistant`, `reply` or `lesson` as
appropriate. Each entry has `model`, `embedded_at`, the ordered chunk
`texts` and `mean` as the vector's PostgreSQL text representation. At
inference time every vector must have existed by the decision cutoff.
Add `--compare` to score the frozen head and the adapter from a single model
load. The comparison includes a stored head when both it and the vectors are
available. The output lists unavailable readers.

The command reads local Mike health, prompt timing and current evidence.
It refuses expired budgets, unsupported inputs, stale proofs, changed
evidence, newer training manifests, incompatible code or corrupted weights.
Its output includes class probabilities and elapsed time. It cannot route
a live request or replace an activated model.

## Tests

```sh
cd scripts/decisions/language
python3 -B -m unittest -v test_replay test_worker test_artifacts test_schedule test_verified test_mixed test_resume test_fast_reader test_side_studies
```

The tests include a tiny, randomly initialized CPU model that exercises the
actual Qwen attention layers and adapter updates twice. Its scores are used
only to check reproducibility.

Run `python3 -B test_sources.py` in the same directory to check the database
queries. This needs a current migrated Mike test template in `mike-test-pg`.
It clones that template, inserts synthetic decisions and changes their sources
one at a time. It verifies that revoked text never leaves the query and a
model trained on the original run cannot be reused. It also checks that an
omission is named without its text, and that a later change to it no longer
matches the frozen selection. Then it drops the clone.
It does not open the capture database.

## Hourly comparisons on one training host

`worker.py` reports host capacity, local service health and the latest group and
class counts for each supported question. This first check uses the trainer's
counts. The read-only check for a single run above shows which cases have usable
text and vectors. Fitting requires both checks, then checks the usable cases
again after tokenization.

Use the permanent checkout on the selected Linux host. It needs a systemd user
manager, Docker access to the local capture database as `mike_adhoc`, Mike
on the loopback inspect port and the local Python environment above. Set
`TRAINING_HOST` to that host's exact name and `PYTHON` to the absolute path of
the virtual environment's Python. Both commands below are read-only. The
second streams and hashes the pinned files without loading the model.

```sh
lang=scripts/decisions/language
"$PYTHON" -B "$lang/worker.py" --base "$QWEN_BASE"
"$PYTHON" -B "$lang/schedule.py" --host "$TRAINING_HOST" --base "$QWEN_BASE"
```

The following command checks the runtime and the base again, validates the
user units and enables the persistent hourly timer. It leaves the rest of
the Mike stack running. Run it again if the checkout, Python or base moves.

```sh
"$PYTHON" -B "$lang/schedule.py" --host "$TRAINING_HOST" --base "$QWEN_BASE" --install
systemctl --user list-timers mike-language-replay.timer
journalctl --user -u mike-language-replay.service -n 10
"$PYTHON" -B "$lang/worker.py" --history
```

To pause, create `$HOME/.pause-decider-fit`. Remove it to resume on the
next timer tick. To turn scheduling off and stop an ongoing fit, run
`systemctl --user disable --now mike-language-replay.timer` followed by
`systemctl --user stop mike-language-replay.service`. The timer runs while
the user manager is active. A missed tick is caught up when it starts again.

For one manual sweep run `"$PYTHON" -B "$lang/worker.py" --run-on "$TRAINING_HOST" --base "$QWEN_BASE" --pause-file "$HOME/.pause-decider-fit"`.
Before loading a language model, the scheduled worker checks for a new
[numeric fit](../challengers/README.md), a [fast text comparison](FAST_READER.md)
and a [lesson comparison](../lesson_pairs/README.md). The comparison of
lessons waits for idle service and enough outcomes in each group. Its last
completed check or result is in `lesson-pairs.json` in the private language
state directory. A failed study cannot promote a model. The pause file and
capacity checks apply to all three.

A sweep starts at most one Qwen comparison and picks
the least recently attempted question first. Each sweep reads the latest run
for each question. After interruption the next writer marks the unfinished
attempt and retries only after all checks pass again. A newer manifest cancels
a running comparison at its next check. The next sweep skips superseded work.

A `refused` entry means a source or outcome failed a proof check. The
report counts the reasons. A previously settled event that reopened needs a
new training manifest. It cannot be skipped to make a comparison succeed.

When a direct comparison finds text it cannot verify, the sweep records it as
`partial` and goes on to the benchmark on verified text for the same manifest.
That benchmark has its own SQLite file, so neither history counts as an earlier
fit of the other. Before a sweep relies on a finished benchmark, it reads the
run again and compares it with the frozen selection. `--history` lists both and
marks the benchmark's rows with `projection`.

The local SQLite history under `$XDG_STATE_HOME/mike/language` (default
`~/.local/state/mike/language`) records digests, reasons and aggregate results.
A completed or insufficient manifest incurs no second fit. The embedding
model, reader code, vector scope and token limit have separate caches. Use the same flags
when reading their history.

For the first comparison the run policy supplies minimum class and test sizes.
Every training class also needs two independent families, as does calibration
as a whole. Later comparisons use the frozen classifier's calibration curve.
Where the larger fit got more answers right, the next fit needs new training
families equal to at least a quarter of the preceding training group count.
A flat, falling or unavailable curve waits for a full new cohort. A withdrawn
or superseded example bypasses this wait. The revised cohort must still have
enough independent evidence.

The planning estimate compares tuned and frozen predictions on calibration
families. It reports the paired sample size for the policy's minimum gain at
80% power and 95% confidence where variance is estimable. The precision
estimate uses the frequency of the rarest observed protected class and a
conservative 10 percentage point margin on its error rate. Neither estimate
authorizes a policy change.

Both manual and scheduled fits require 16 GiB of available host memory to
begin. Any in-flight Mike request or unavailable activity signal prevents a
start. The worker checks memory between examples, checks for new requests at
the first checkpoint after five seconds, and rechecks load, local health and
prompt timings after 30 seconds. Busy or unavailable services, load above
75% of available CPUs or more than 5% late or failed timed prompts in the
last two minutes stop a fit. Each scheduled sweep has a four-hour training
budget and a systemd timeout of four hours and five minutes. Its cgroup
allows one CPU, up to 20 GiB of memory and no swap.

## Offline policy comparison

Each private bundle includes the validation winner's probabilities for
scored calibration and test examples. Its confidence floor is selected on
paired calibration cases with the caller's cutoffs, error costs and protected
classes. The floor remains unset without 20 paired cases, known cutoffs and
a safe threshold. A single axis cannot settle a whole-call policy.

Run the comparison from the checkout root with the same Python and base.
The pipe carries private example identifiers and labels. If the same refit
selected a compact context head, the pipe also carries its weights and the
test inputs Mike recorded when it asked. Keep it local.

```sh
"$PYTHON" -B scripts/decisions/language/handoff.py "$ARTIFACT_DIGEST" --base "$QWEN_BASE" \
  | scripts/cx run -p mike-base --example reader_handoff -- "$ARTIFACT_DIGEST"
```

The exporter verifies the manifest, base, reader code, weight files and
comparison hashes. It rereads the latest run, policy and every independent
proof in one read-only transaction. It excludes reconstructed-vector runs
and refuses changed evidence. The tool compares the candidate in shadow.
When the compact reader is available, `raw_context_comparison` reports
how the validation winner fared against it on the same test examples.
The Rust scorer checks the compact digest and uses the recorded inputs.
Wins and losses count only cases both readers scored, before applying their
confidence thresholds. Missing scores stay visible. Only the digest of this
additional payload goes into the saved handoff.

This comparison cannot activate a reader. Frozen and tuned Qwen readers
remain offline. Serving them would require compatible decision-time inputs
and the same timing and rollback checks as the compact head.
