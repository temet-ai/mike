#!/bin/zsh
# run.sh train: trains the model. run.sh score: scores the model before and after on the same unseen cases. Run it again after a stop: it goes on.
here=${0:A:h}; part=${1:-train}; cd ~/.local/share/mike/one-model || exit 1
[[ -f run.pid ]] && kill -0 "$(<run.pid)" 2>/dev/null && { echo "it is still running"; exit 1 }
echo $$ > run.pid; trap 'rm -f run.pid' EXIT
say() { print -r -- "$(date '+%H:%M:%S') $*" >> run.log }
nohup zsh $here/guard.sh > /dev/null 2>&1 < /dev/null &
try=0
while [[ ! -f trained ]]; do
  say "training"; at=$(cat adapter/state.json 2>/dev/null)
  if venv/bin/python -u $here/train.py >> train.log 2>> run.err; then touch trained; say "trained"
  else say "training stopped by an error"; [[ $(cat adapter/state.json 2>/dev/null) == $at ]] && try=$((try + 1)) || try=0; (( try >= 3 )) && { say "training failed"; exit 1 }; sleep 30; fi
done
[[ $part == train ]] && exit 0
for set in test labelled; do for who in before after; do
  [[ -s $who-$set.txt ]] && continue
  say "scoring $who on $set"; [[ $who == after ]] && with=best || with=""
  venv/bin/python -u $here/score.py start-4bit "$with" 12 $set > $who-$set.part 2>> run.err && mv $who-$set.part $who-$set.txt || { say "scoring failed"; exit 1 }
  say "$who on $set: $(tail -1 $who-$set.txt)"
done; done
say "all done"
