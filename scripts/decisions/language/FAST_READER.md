# Comparing word sequences and stored vectors

`fast_reader.py` checks whether a local classifier can tell when a check ran or work shipped. It reads the saved turn judge run, its numeric model, its evidence and its recorded exchange. The result is an offline comparison. It cannot switch the answerer, supply training labels or export a model.

Use the language worker’s Python environment with NumPy, SciPy and scikit-learn. Run these commands from the repository root on the capture host.

```sh
"$PYTHON" -B scripts/decisions/language/fast_reader.py "$RUN_ID"
"$PYTHON" -B scripts/decisions/language/fast_reader.py "$RUN_ID" --reconstruct-vectors
"$PYTHON" -B scripts/decisions/language/fast_reader.py --history "$RUN_ID"
```

The first command accepts only vectors that were available at decision time. The second also accepts later embeddings of the exact same text. It marks the result `reconstructed` and counts the cases that used later embeddings. That comparison cannot establish what a live reader would have seen.

The worker runs `--one --reconstruct-vectors` in a separate process. It checks the newest saved numeric model of each eligible question and attempts one fresh comparison. It gives priority to questions that have waited longest. A pause or host capacity check can postpone a run. An unchanged input and software digest skips refitting. An ineligible run cannot make an earlier one current again.

## Reading the scores

Each study keeps its original time windows and work families. It drops any text the language review cannot safely reconstruct and lists the reasons. An unexplained omission, reopened label or changed proof invalidates the whole comparison. Indirect readings and notes from reviewing sessions may train only.

- `verified_text` compares the saved numeric model with regularised logistic regression on individual words and on words, pairs and triples. Words from the current request and final reply occupy separate columns. The reader uses at most 512 words of each role. The vocabulary and inverse document frequencies come only from training rows.
- `prompt` repeats the text comparison where the request has a proven EmbeddingGemma vector. It adds a probe on that vector and a combined probe on the vector and word sequences.
- `prompt_and_closing` requires proven vectors for both roles. It uses both in the vector and combined probes. A missing or changed closing excludes the case from this study. The two vector studies each have to meet the trainer’s support requirements.

Every study compares the methods on identical evaluation cases within that study. The saved model keeps its original, usually larger training set. Before comparing it, the script reproduces its correct count and log loss on the full original test. `numeric_train_cases` and `support` show the difference in training coverage. The probabilities use the most likely answer before live confidence and fallback rules.

The script lists the lowest calibration loss separately from the later results. `test` covers questions settled by execution receipts. `test_apart` covers outcomes of questions that a receipt left open. Check positive counts, false answers and the number of independent families before interpreting accuracy. `paired_95_pp` is the 95% interval for the difference in percentage points against the saved model, from 10,000 paired resamples of whole families. These comparisons are exploratory.

`timing` reports feature construction, fitting and batch prediction separately. `elapsed_seconds` includes the two evidence reads. The times estimate the cost of an offline study on this host. Live latency still needs a separate measurement.

## What is kept

The private language state directory holds the shared verified selection for incomplete manifests. Its `fast_reader` subdirectory holds aggregate reports keyed by software and input digests. Words, vocabulary, vectors and fitted weights stay in memory. The reader checks the evidence again before saving. `--history` verifies the inputs against the current database before displaying scores and withholds any it cannot reproduce. Without a run ID it checks up to eight recent runs.
