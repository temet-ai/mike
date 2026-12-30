#!/bin/zsh
# run.sh train: trains the model. run.sh score: scores the model before and after on the same unseen cases. Run it again after a stop: it goes on.
# While a deploy compiles on this machine (scripts/lib/model-training.sh) it saves, waits and then goes on.
here=${0:A:h}; part=${1:-train}; cd ~/.local/share/mike/one-model || exit 1
[[ -f run.pid ]] && kill -0 "$(<run.pid)" 2>/dev/null && { echo "it is still running"; exit 1 }
echo $$ > run.pid; trap 'rm -f run.pid' EXIT
say() { print -r -- "$(date '+%H:%M:%S') $*" >> run.log }
nohup zsh $here/guard.sh > /dev/null 2>&1 < /dev/null &
hold() {
  while [[ -f pause ]]; do
    kill -0 "$(<pause)" 2>/dev/null || { rm -f pause; break }
    [[ -f held ]] || { say "waiting for a build"; touch held }; sleep 1
  done; rm -f held
}
try=0
while [[ ! -f trained ]]; do
  hold; say "training"; at=$(cat adapter/state.json 2>/dev/null)
  venv/bin/python -u $here/train.py >> train.log 2>> run.err; ended=$?
  if (( ended == 0 )); then touch trained; say "trained"
  elif (( ended != 75 )); then say "training stopped by an error"; [[ $(cat adapter/state.json 2>/dev/null) == $at ]] && try=$((try + 1)) || try=0; (( try >= 3 )) && { say "training failed"; exit 1 }; sleep 30; fi
done
[[ $part == train ]] && exit 0
for set in test labelled; do for who in before after; do
  [[ -s $who-$set.txt ]] && continue
  [[ $who == after ]] && with=best || with=""; ended=75
  while (( ended == 75 )); do hold; say "scoring $who on $set"; venv/bin/python -u $here/score.py start-4bit "$with" 12 $set > $who-$set.part 2>> run.err; ended=$?; done
  (( ended == 0 )) && mv $who-$set.part $who-$set.txt || { say "scoring failed"; exit 1 }
  say "$who on $set: $(tail -1 $who-$set.txt)"
done; done
say "all done"
