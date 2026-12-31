# One model for every decision

mike asks one local model all its questions. These scripts train that model on what happened in real sessions (#718).
mike's scheduled job `decision_model` runs them every night with `mike decisions train`. They are built into mike: a change here is in use once mike is deployed. They run on the machine that serves it, one with Apple silicon, in `~/.local/share/mike/one-model`, next to the live model.

| File | What it does |
|---|---|
| `nightly.sh` | One night: new outcomes, a training, and the trained model goes live. Then both models are scored, for the record. After a stop it goes on in the next hour, by day too. Run by hand it starts at any hour |
| `prepare.py . 80 50 2400` | Splits the examples. The first time it takes all of them, later those that never trained, the newest first, and a sample of the others: 2,400 a night. `split.json` lists the ones that trained. The test holds at most 20 cases of a question and at most a fifth of them, whole sessions at a time, only sessions that never trained, and every reserved group. All other outcomes train, those of an earlier test too. The two numbers cap how often one answer to one question may train: from outcomes, and from labels |
| `run.sh train`, `run.sh score` | Trains, or scores the model before and the new one on the same unseen cases. After a stop, run it again: it goes on from the last save |
| `train.py` | LoRA on the 4-bit model, one example at a time. Only the answer's word is worked out, which keeps it under 8 GB. Of a text over 20,000 characters the middle is cut out: 28,000 characters took 8.5 GB and left 8% of the memory free. Every 800 steps it checks 240 unseen cases and keeps the best version in `best/` |
| `guard.sh` | Asks the live model a real question each minute while a training runs, and starts it again when it cannot answer. Its `/health` says ok also when every call fails |
| `score.py`, `check.py` | How often a model is right, per question, beside always giving the commonest answer. `score.py` takes the cases of each answer in turn, so that the commonest answer alone does not score well, and goes on where a stop left it |
| `scores.py` | Turns the scores into the figures mike records. They decide nothing |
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
- A check on 80 cases went from 0.629 to 0.843 because of a few cases the model was sure and wrong about, while the loss on
  each example before it was learned still fell. The check now has 240 cases and caps what one case can cost.
- The test once held 6,673 of 17,290 outcomes, for good, while 12 cases of a question were scored. How a turn was delivered
  had 20 outcomes and all of them were in it, so that question never trained.
- Texts over 6,500 characters were left out until 31 December 2026. They are one in seven, and nearly all of the outcomes
  for some questions.
- `score.py` worked out the answer at every word and kept the memory it had used: 8.6 GB, with 7% free beside the live
  model. It asks for the last word only and keeps at most 256 MB, which takes 4.3 GB.
- A deploy starts mike again, and with it ends the night's run. On 31 December the scoring stopped at 07:01 and the job was
  not due before 22:05. The job now looks every hour and goes on with a night that was cut off.
- A build beside the training took free memory down to 8%. A deploy now makes the training save and wait, and a compile
  ahead of a merge is left out while it runs (`scripts/lib/model-training.sh`). Start no other large build there meanwhile.
