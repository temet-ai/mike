#!/bin/zsh
# While a training runs: asks the live model a real question each minute and starts it again when it cannot answer.
cd ~/.local/share/mike/one-model || exit 1
me=gui/$(id -u); job=ai.temet.mike.local-judge; plist=~/Library/LaunchAgents/$job.plist; bad=0
after() { plutil -extract ProgramArguments json -o - $plist | tr -d '[]"' | tr ',' '\n' | sed 's/\\//g' | grep -A1 -x -- "$1" | tail -1 }
url=http://$(after --host):$(after --port)/v1/systemone
ask='{"state":"{\"n\": 1}","questions":{"ok":{"type":"noul","instructions":"Is n one?","criteria":{"true":"It is.","false":"It is not."}}}}'
while [[ -f run.pid ]] && kill -0 "$(<run.pid)" 2>/dev/null; do
  if curl -sf -m 30 -H 'content-type: application/json' -d "$ask" $url > /dev/null; then bad=0; else bad=$((bad + 1)); fi
  if (( bad >= 2 )); then
    print -r -- "$(date '+%H:%M:%S') the live model could not answer; started again" >> run.log
    launchctl bootout $me/$job; for i in {1..20}; do launchctl bootstrap $me $plist 2>/dev/null && break; sleep 1; done; bad=0; sleep 20
  fi
  sleep 60
done
