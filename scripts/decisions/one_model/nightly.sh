#!/bin/zsh
# One night of the decision model: new outcomes, a training from the live model, and the trained model goes live. Then both are scored, for the record.
# Runs on the machine that serves the model, started by mike's scheduled job decision_model. Elsewhere it ends at once.
# The hourly schedule starts one from 20:00 to 04:00 UTC only. Started by hand it runs at any hour, and one that was cut off goes on at any hour.
set -u; here=${0:A:h}; home=~/.local/share/mike/one-model; mike=${MIKE_BIN:-$(command -v mike || echo ~/.local/bin/mike)}
[[ -f ~/Library/LaunchAgents/ai.temet.mike.local-judge.plist && -d $home ]] || { echo "this machine does not serve the decision model"; exit 0 }
cd $home || exit 1; say() { print -r -- "$(date '+%H:%M:%S') $*" | tee -a run.log }
for busy in night.pid run.pid; do [[ -f $busy ]] && kill -0 "$(<$busy)" 2>/dev/null && { say "a training is still running"; exit 0 }; done
echo $$ > night.pid; trap 'rm -f night.pid' EXIT
reader() { zsh $here/reader_night.sh || say "the reader stays as it is" }  # at most once a night, whatever becomes of this model's
[[ -f reader/going && ! -f going ]] && reader  # its night was cut off
if [[ ! -f going ]]; then
  hour=${ONE_MODEL_HOUR:-$(date -u +%H)}; [[ ${MIKE_JOB_TRIGGER:-} == schedule ]] && (( 10#$hour >= 4 && 10#$hour < 20 )) && { echo "a training starts at night"; exit 0 }
  (umask 077; $mike decisions training-set --out $home/examples.jsonl) || { say "no examples could be written"; exit 1 }
  report=$(venv/bin/python $here/prepare.py . 80 50 2400) || { say "the examples could not be split"; exit 1 }
  new=$(print -r -- $report | venv/bin/python -c 'import json,sys; print(json.load(sys.stdin)["new"])'); say "examples: $report"
  (( new < ${ONE_MODEL_LEAST_NEW:-60} )) && { say "only $new new examples, nothing to train"; reader; exit 0 }
  rm -rf adapter best trained served train.log run.err scores.json questions.json *-test.txt(N) *-labelled.txt(N) *.done(N); print -r -- $report > examples.json; date -u +%Y-%m-%dT%H:%M:%SZ > going
fi
failed() { say "$1"; $mike decisions model-run --folder $home --failed "$1"; reader; exit 1 }
[[ -d start-4bit ]] || venv/bin/python -m mlx_lm convert --hf-path start --mlx-path start-4bit -q --q-bits 4 > /dev/null 2>> run.err || failed "no 4-bit copy to train on"
why() { local said="$(tail -1 run.log)" error="$(tail -1 run.err 2> /dev/null)"; print -r -- "$said${error:+: $error}" }
caffeinate -i zsh $here/run.sh train || failed "$(why)"
if [[ ! -s served ]]; then
  name=mike-decisions-$(date +%Y%m%d); rm -rf fused previous
  zsh $here/pack.sh $name && zsh $here/serve.sh $name || failed "$name could not be put live"
  print -r -- $name > served; say "$name is live"
fi
caffeinate -i zsh $here/run.sh score && venv/bin/python $here/scores.py $home || say "the scores are not complete"
$mike decisions model-run --folder $home --name "$(<served)" --went live || { say "the training could not be recorded, it is tried again in the next hour"; exit 1 }
[[ -d fused ]] && { rm -rf previous start-4bit; mv start previous; mv fused start }
mv split.next.json split.json; rm -f going trained served
for old in ~/.local/share/mike/models/mike-decisions-*.gguf(NOm[1,-3]); do rm -f -- "$old"; done
reader
