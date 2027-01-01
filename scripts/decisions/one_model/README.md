# One model for every decision

mike asks one local model all its questions. These scripts train that model on what happened in real sessions (#718).
mike's scheduled job `decision_model` runs them every hour, day and night, with `mike decisions train`. They are built into mike: a change here is in use once mike is deployed. They run on the machine that serves it, one with Apple silicon, in `~/.local/share/mike/one-model`, next to the live model.

| File | What it does |
|---|---|
| `nightly.sh` | One training: new outcomes, the training, and the trained model goes live. Then both models are scored: for the record, and because the next training takes more of the questions this one got wrong. After a stop it goes on in the next hour. It is named after the hours it once kept to |
| `prepare.py . 80 50 2400` | Splits the examples. The first time it takes all of them, later those that never trained, the newest first, and a sample of the others: 2,400 a night. More of them go to the questions the last model got wrong (`questions.json`) and to those with few cases. A case that comes back has its options in a new order. `split.json` lists the ones that trained with a hash of their text, so that a case whose question is put differently now trains as a new one, and the sessions they came from. The test holds at most 20 cases of a question and at most a fifth of them, whole sessions at a time, only sessions that never trained, and every reserved group. One message sent to several sessions counts once in it. All other outcomes train, those of an earlier test too. The two numbers cap how often one answer to one question may train: from outcomes, and from labels |
| `run.sh train`, `run.sh score` | Trains, or scores the model before and the new one on the same unseen cases. After a stop, run it again: it goes on from the last save |
| `train.py` | LoRA on the 4-bit model, one example at a time. Only the answer's word is worked out, which keeps it under 8 GB. Of a text over 20,000 characters the middle is cut out: 28,000 characters took 8.5 GB and left 8% of the memory free. Every 800 steps it checks 240 unseen cases and keeps the best version in `best/` |
| `guard.sh` | Asks the live model a real question each minute while a training runs, and starts it again when it cannot answer. Its `/health` says ok also when every call fails |
| `score.py`, `check.py` | How often a model is right, per question, beside always giving the commonest answer. `score.py` takes the cases of each answer in turn, so that the commonest answer alone does not score well, and goes on where a stop left it |
| `scores.py` | Turns the scores into the figures mike records. They decide nothing |
| `serve.sh <name>` | Changes the login service and mike's settings to a packed model, and puts the old one back when it cannot answer |
| `pack.sh <name>` | Turns `best/` into a file the live server loads, with the question format of the live one |
| `live_text.py` | Writes a case kept outside mike as the question the model is asked. It must match `ours/prompt.rs` and `ours/fit.rs` |

## The reader

A small encoder that gives the shares of every answer in a few milliseconds, on the Neural Engine of the Mac that serves
the model (#1067). mike asks it when the server at `local_answers.url` is `reader_server.m`.

| File | What it does |
|---|---|
| `reader_night.sh` | One training of the reader, run by `nightly.sh` when the last one is over four hours old: the steps below, one after the other. It records the reader as live only when the server says that it uses it |
| `reader_teach.py` | The larger model answers up to 600 past calls each time for the reader to learn from, drawn by how often a question is asked and how often the reader got it wrong the last time, and one in five at random |
| `reader_cases.py` | Everything the reader learns from, as the token numbers mike makes of it: what happened, what several models agree on, and what the larger model said of past calls, with its probabilities. No session and no text of the test is learned from |
| `reader_train.py`, `reader_model.py` | The training, on the GPU, in MLX. Each time it starts from the same practised encoder in `reader/encoder` and not from the last reader, so the test is always new to it |
| `reader_engine.py` | Writes a trained reader as the server loads it: a Core ML program for each page length, the word table, and the weights that turn a reading into answers. Its head says what a page looks like and why |
| `reader_exam.py` | Writes the exam a reader brings with it: 24 made-up pages and the shares the encoder gives when it is worked out in numpy. It says whether the engine and the server work as they should, not how often the reader is right |
| `reader_pack.sh <weights> <tokenizer.json>` | Runs it and moves the folder into `~/.local/share/mike/readers` when it is complete. The server finds it within five seconds. The three newest readers stay |
| `reader_server.m`, `reader_pages.h` | The server. `reader_pages.h` is the request and the checks on it |
| `reader_install.sh <address> <port>` | Compiles the server and has launchd run it as `ai.temet.mike.decision-reader`. The new one loads beside the running one first and takes its place when it answers, so calls fail for a second or two and not for the minute a first load takes. The server before it comes back when the new one does not answer |
| `reader_check.py <address> <port>` | Asks a running server: a part must get the same shares wherever it stands on a page, bad requests must be refused, and a request somebody waits for must go first |

### How the server repairs itself

| What goes wrong | How it shows | What happens |
|---|---|---|
| A new reader cannot be loaded, or gives wrong shares | It fails its exam twice when it is loaded | It is left out and told in the log. The reader before it goes on |
| A running reader starts to give wrong shares | One case of the exam every ten seconds, between calls. A share is wrong when it is off by more than 0.02, twice in a row | The server ends, launchd starts it a second later, and it loads everything anew. Damage made on purpose was found after 7 seconds |
| The engine fails several times in a row | The calls fail | The same |

### What makes a reader's call slow

Measured on an M3 Pro with the 17M encoder, 512 tokens, on 31 December 2026. Look here first when calls get slow.

| What happens | What a call then takes | What holds it off |
|---|---|---|
| macOS lets a thread that has slept go on on a slow core at 0.9 GHz | 2.5 ms on the engine, not 1.9 | A user-interactive thread inside a work interval with a deadline |
| Every core sleeps while the engine works, and macOS slows the whole chip | 3.4 ms on the engine, and 5.6 in one of 20 calls, not 2.3 and 2.4. In a burst each further page takes 3.9 and not 2.0 | One core is kept busy while a request is answered. Something else that keeps the processor busy hides this, so measure on a quiet Mac |
| Another program uses the engine, such as macOS's photo analysis | 200 tokens: 15 ms, 73 in one of 20 calls and 110 at worst, not 1.2, 1.6 and 1.7 | The engine takes the page of the more important thread first, and a real-time thread has no importance there. So the threads are user-interactive and not real-time. Beside 14 busy threads that costs 0.5 ms in one of 20 calls |
| Several requests come at once | The last of 8 waits for 8 pages, 17 ms | A request with the header `x-lane: waited` goes before those without it |
| A packet is lost on the Wi-Fi | 200 to 380 ms, while `x-read-ms` stays small | The side that asks sends the request again after 15 ms |
| The engine's controller switches off after 5 s without work | 20 to 24 ms | Any page every 4 s |
| macOS lets go of a program after 10 s without use | 3.5 to 5 ms, not 2.4 | Each page length reads a small page every 8 s |
| The Mac's Wi-Fi radio naps between packets | up to 100 ms more on the way | A packet of one byte every 0.1 s from the machine that asks: of 61 echoes none took over 4 ms, without it 7 of 56 took over 20. The Mac itself may not send it: macOS refuses background programs the local network |
| A program has an operation the engine cannot do | a fifth more, and the processor's share is the first to suffer | `MLComputePlan` lists where each operation runs. All of them belong on the engine |
| A table of numbers is over 2 MB | a quarter more | One operation for each head, and long pages in halves |

The first load of a new reader takes about a minute, because macOS compiles its programs once. The one before it answers
meanwhile.

`test_reader_engine.py` needs a Mac with coremltools, and `test_reader_train.py` one with mlx: it holds the trainer against the encoder the exam uses. It holds the programs against the encoder written out in numpy, the one the exam uses.

## Live calls

[The proxy](../../../crates/mike-features/src/proxy/mod.rs) signals a chat request when Decisions is on.
[The reader client](../../../crates/mike-base/src/llm/decisions/ours/reader/mod.rs) loads the reader
description and tokenizer in the background on startup and sends an empty read on activity after
a rest. On a remote connection it sends a
byte every 100 ms for up to one minute after the hint. A real read keeps the existing ten-minute
window. An empty read produces no decision. Once the reader takes over, its calls bypass the GPU
queue and the trainer continues on the original port. The first real read after a successful
empty read records the elapsed milliseconds since that reply in `usage.parts_ms.after_wake`.

[The caller](../../../crates/mike-base/src/llm/decisions/ours/activity.rs) signals again every 250 ms
while someone waits for a local decision. Each UDP datagram holds eight ASCII bytes
(`mike-v1A` for activity or `mike-v1W` for a waited call) and a big-endian 64-bit Unix timestamp
in milliseconds. The destination is the model's HTTP port number on loopback or an allowed
numeric private address. The signal has no reply and carries no request data.

[The trainer](live_first.py) binds the address and port in the serving job during training,
validation and scoring. Activity expires after five seconds and a waited call after 750 ms.
A packet over 250 ms ahead of the receiving clock is ignored. Keep the clocks in sync.
A missing packet or unavailable socket lets work continue. Check `run.log` for the listener
status, each wait and the cumulative seconds for that process.

The trainer checks before every example and between the forward pass and groups of four layers
in the backward pass. After a minute without a live hint it takes whole steps again until it
receives a hint between examples. This keeps the usual training speed when the reader answers
on its own processor. [MLX can evaluate a graph in parts](https://ml-explore.github.io/mlx/build/html/usage/lazy_evaluation.html#when-to-evaluate).
It finishes evaluating the full gradient tree before the optimizer step. It checks for a
build pause at most 50 ms into each sleep and retains the usual checkpoint boundary.

Each process starts with ten seconds available to wait and earns one back per five seconds
of work, up to ten. Only waited calls can use the last four seconds. Even continuous requests
leave time for training. A long GPU operation already in progress can still delay an answer.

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
- "Which topic does this lesson belong to" was right in 2 of 12. Every topic is offered with a lesson as an example, but in all
  98 cases that trained the example was blank: `authored_topics.sql` left it out. Look at a few cases of a weak question in
  `examples.jsonl`, beside what `decisions.records` shows was asked live, before looking anywhere else.
- 1,112 of 17,293 cases trained with `_learning` in their text, numbers mike keeps for itself and takes out before it asks. In all
  20 cases of how a turn was delivered they were 94% of the text, and what was said had been cut to make room for them.
- The model went by where an option stands: with the options in another order it gave the same answer in 13 of 20 cases of the
  topic question and in 5 of 10 of "which exchange is the message about".
- "Which thread" was right in 3 of 10, and 5 of the 7 wrong ones were one message sent to five sessions.
