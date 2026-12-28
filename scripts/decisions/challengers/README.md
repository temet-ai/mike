# Compare models on the same decisions

Use the language worker’s Python environment with NumPy, scikit-learn and
PyTorch. Run these commands on the capture host.

```sh
"$PYTHON" -B scripts/decisions/compare-methods --one
"$PYTHON" -B scripts/decisions/compare-methods "$RUN_ID" --full
"$PYTHON" -B scripts/decisions/compare-methods --history "$RUN_ID" --full
```

Without a run number the command considers the latest run of each question.
It accepts binary models with a measured full learning curve and numeric
inputs. It skips readers that used stored context vectors, ranked choices and
questions without an eligible model. A cached result costs no fit. History
checks the current proofs and omits reports from older software versions.

The learner reads only rows in the saved partitions. It verifies revisions,
answer agreement, family separation, time windows and reservations. It checks
the latest facts for turns and the current comparison rule for lessons.
An invalid primary example stops the comparison. A related question that
cannot be verified drops out of the multi-task fit. The saved model must
reproduce the full test count and mean log loss before any fit starts.

## What the comparison measures

Each fit uses the saved model's clipping, scaling and input columns.

* Boosted trees split the numeric inputs into small groups.
* A small neural network learns a representation and a binary answer together.
* The contrastive fit also draws together examples with the same answer and
  separates the nearest contrary example. It forms pairs across work families.
* The multi-task fit shares a representation between related questions and
  fits a separate output for each. It can use up to three questions with the
  same point and variant. Only their earlier training rows qualify. A column
  unique to the main question gives no gradient on the other tasks. An unknown
  answer never becomes a negative example.

The neural fits use ten epochs and one CPU thread. The limit is 8,192 rows
for training and the same number for calibration and test together, with up
to 4,096 columns. There is no text or generated training data in this study.

The calibration choice requires both answers in the approved population,
at least two families, more correct answers, lower log loss and no drop in
overall correct answers. A null choice means too little calibration support.
This choice is exploratory. Only Mike's production trainer can change routing.

Read `test.approved` for historical labels from approved sources and
`test.all` for the full saved test. A label from an approved source does
not establish that Mike actually asked the question live. Use the production
comparison for that. The detailed report splits out each source, fixes,
new errors, false positives and negatives, log loss, Brier score and a paired
95% interval from 10,000 draws of whole work families. These are predictions
before confidence cutoffs or fallback. Reusing a test window for exploration
calls for confirmation on new work.

The scheduled worker tries one new numeric comparison per sweep. Reports
under `$XDG_STATE_HOME/mike/challengers` (default `~/.local/state/mike/challengers`)
contain aggregates and digests. Training data and fitted parameters stay in
memory. The elapsed fit includes imports, training and batch prediction.
It cannot tell you how long a live request will take.

## Whether a challenger is only overconfident

A challenger can get more answers right than the saved model and still have
a worse log loss, because it is too sure of its mistakes. On 28 December 2026
the multi-task fit for run 196 got 125 of 199 shipment answers right against
117 for the saved model, with a log loss of 1.320 against 0.669.
`temperature_scaling` in the full report shows how much of such a gap one
number can close. Read it from an existing report without a new fit:

```sh
"$PYTHON" -B scripts/decisions/compare-methods --history "$RUN_ID" --full |
  jq '.[] | {run_id, temperature_scaling}'
```

Each challenger's log-odds are divided by one temperature. Above 1 it moves
every probability towards 50%, and below 1 away from it. No intercept is
fitted, so every answer at the 0.5 cutoff stays the same and so do the counts
of right answers, fixes and new errors.

The temperature is the one with the lowest mean log loss over all calibration
rows. Test answers play no part in it. It comes from the 31 steps the
production trainer tries for the saved model, from 0.39 to 6.73, and a tie
goes to the step nearest 1. The saved model already has its own temperature
and is not scaled again. The fit needs both answers in calibration, each from
at least two work families. Otherwise the state is `declined` with the reason.

For each challenger, compare these under `log_loss.test`, for `all` and for
`approved`:

* `raw` is the log loss in the main report.
* `scaled` is the log loss after the temperature.
* `saved` is the log loss of the saved model.

Scaling helped if `scaled` is below `raw`. The challenger's probabilities beat
the saved model's only if `scaled` is also below `saved`. Answering 50% every
time scores 0.693, so a `scaled` value near that says little about the cases.
`at_limit` means the best temperature was the first or last step, and a
wider range might fit better. The values under `log_loss.calibration` come from
the rows that chose the temperature, so they are not evidence of a gain.
`approved` is null when a part has no approved cases.

This is a report only. The calibration choice still uses the raw scores, and
Mike's production trainer does not read it.

## What Mike can use directly

`learning_runs.metrics.ngram_fit` compares the production fit with and
without adjacent word pairs and triples. It records coverage, losses and
errors for calibration and the later test. The trainer hashes each role
separately, counts each slot once per text and divides by the number of
texts. There are 256 slots per order per role. It preserves the original
single words and numeric facts. A new message, sentence or numeric identifier
ends a phrase. A caller supplying its own numbers controls which texts enter
this calculation.

When the binary fit reaches the largest regularisation setting and has both
facts and many word columns, it also tries scaling word inputs down by 3
or 10. The baseline can omit all words. A null `selected_factor` means it
chose that last option. The report records the calibration scores of each
trial. Neither penalty selection nor the decision to use phrases reads future
test outcomes.

`learning_runs.metrics.population_fit` reports a separate trial for checks
and shipments. A verified outcome on a question the receipt left open has
four times the weight of a routine example. The report distinguishes these
examples from actual matches to live questions. Calibration must support both
answers across independent families. Any regression on the protected cases,
coverage, mistakes or cost can veto a change. The usual evidence, timing
and activation checks still apply.
