# One model for every decision

mike asks one local model all its questions. These scripts train that model on what happened in real sessions (#718).
mike's scheduled job `decision_model` runs them every night (`scripts/decision-model`). They run on the machine that serves it, one with Apple silicon, in `~/.local/share/mike/one-model`, next to the live model.

| File | What it does |
|---|---|
| `nightly.sh` | One night: new outcomes, a training, a score of both models, and the better one goes live. After a stop it goes on in the next hour |
| `prepare.py . 80 50 1600` | Splits the examples. The first time it takes all of them, later every new one and a sample of the old. The test holds the newest work of each question, whole sessions at a time, and every reserved group. The two numbers cap how often one answer to one question may train: from outcomes, and from labels |
| `run.sh` | Trains, then scores today's model and the new one on the same unseen cases. After a stop, run it again: it goes on from the last save |
| `train.py` | LoRA on the 4-bit model, one example at a time. Only the answer's word is worked out, which keeps it under 5 GB. Every 400 steps it checks 80 unseen cases and keeps the best version in `best/` |
| `guard.sh` | Asks the live model a real question each minute while a training runs, and starts it again when it cannot answer. Its `/health` says ok also when every call fails |
| `score.py`, `check.py` | How often a model is right, per question, beside always giving the commonest answer |
| `better.py` | Decides: the new model goes live when it is right more often on outcomes and labels together |
| `serve.sh <name>` | Changes the login service and mike's settings to a packed model, and puts the old one back when it cannot answer |
| `pack.sh <name>` | Turns `best/` into a file the live server loads, with the question format of the live one |
| `live_text.py` | Writes a case kept outside mike as the question the model is asked. It must match `ours/prompt.rs` and `ours/fit.rs` |

## Where the examples come from

- `examples.jsonl`: `mike decisions training-set --out examples.jsonl`. What happened later proved each answer.
- `labelled.jsonl`: cases that several Claude models answered apart from each other, only where all of them agree. They
  fill the questions whose outcomes are few or have one answer only. They never count in the test on outcomes.
- `reserved.json`: `SELECT json_agg(group_key) FROM decisions.learning_reserved_groups`.

These files hold what sessions said. Keep them out of a repository and delete them when they are no longer needed.

## What went wrong before

- `mlx_lm lora` works out the answer at every word of the text. On 30 December 2026 that used up the graphics memory after
  11 minutes, and the live model failed every call until it was started again.
- A learning rate of 1e-4 made the model right more often (134 of 182 against 124 of 178) and far too sure where it was
  wrong. 2e-5 is in use since.
- Start no build on that machine while it trains: one took free memory down to 8%.
