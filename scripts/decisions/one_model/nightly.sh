#!/bin/zsh
# One night of the decision model: new outcomes, a training from the live model, a score of both, and the better one goes live.
# Runs on the machine that serves the model, started by mike's scheduled job decision_model. Elsewhere it ends at once.
set -u; here=${0:A:h}; home=~/.local/share/mike/one-model; mike=${MIKE_BIN:-$(command -v mike || echo ~/.local/bin/mike)}
[[ -f ~/Library/LaunchAgents/ai.temet.mike.local-judge.plist && -d $home ]] || { echo "this machine does not serve the decision model"; exit 0 }
cd $home || exit 1; say() { print -r -- "$(date '+%H:%M:%S') $*" | tee -a run.log }
[[ -f run.pid ]] && kill -0 "$(<run.pid)" 2>/dev/null && { say "a training is still running"; exit 0 }
if [[ ! -f going ]]; then
  (umask 077; $mike decisions training-set --out $home/examples.jsonl) || { say "no examples could be written"; exit 1 }
  report=$(venv/bin/python $here/prepare.py . 80 50 1600) || { say "the examples could not be split"; exit 1 }
  new=$(print -r -- $report | venv/bin/python -c 'import json,sys; print(json.load(sys.stdin)["new"])'); say "examples: $report"
  (( new < ${ONE_MODEL_LEAST_NEW:-60} )) && { say "only $new new examples, nothing to train"; exit 0 }
  rm -rf adapter best trained train.log *-test.txt(N) *-labelled.txt(N); print -r -- $report > examples.json; date -u +%Y-%m-%dT%H:%M:%SZ > going
fi
[[ -d start-4bit ]] || venv/bin/python -m mlx_lm convert --hf-path start --mlx-path start-4bit -q --q-bits 4 > /dev/null 2>> run.err || { say "no 4-bit copy to train on"; exit 1 }
if ! caffeinate -i zsh $here/run.sh; then $mike decisions model-run --folder $home --failed "$(tail -1 run.log)"; exit 1; fi
name=mike-decisions-$(date +%Y%m%d)
if venv/bin/python $here/better.py $home; then
  if zsh $here/pack.sh $name && zsh $here/serve.sh $name; then
    rm -rf previous start-4bit; mv start previous; mv fused start; went=live; say "$name is live"
  else went=failed; say "$name was right more often but could not be put live"; fi
else went=kept; say "the model in use stays: the new one was not right more often"; fi
$mike decisions model-run --folder $home --name $name --went $went
mv split.next.json split.json; rm -f going trained
for old in ~/.local/share/mike/models/mike-decisions-*.gguf(NOm[1,-3]); do rm -f -- "$old"; done
[[ $went != failed ]]
