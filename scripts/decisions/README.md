# Evidence about decisions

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
