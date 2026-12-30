#!/bin/zsh
# Puts a packed model live on this machine: serve.sh <name>. The one before it comes back when the new one cannot answer.
set -u; name=$1; me=gui/$(id -u); job=ai.temet.mike.local-judge; plist=~/Library/LaunchAgents/$job.plist; model=~/.local/share/mike/models/$name.gguf; api=${MIKE_INSPECT_URL:-http://127.0.0.1:9989}
[[ -s $model ]] || { echo "no $model"; exit 1 }
value() { /usr/libexec/PlistBuddy -c "Print :ProgramArguments:$1" $plist }
at() { local i=0; while true; do [[ $(value $i 2>/dev/null) == "$1" ]] && { echo $((i + 1)); return }; i=$((i + 1)); (( i > 60 )) && return 1; done }
start() { launchctl bootout $me/$job 2>/dev/null; for i in {1..30}; do launchctl bootstrap $me $plist 2>/dev/null && break; sleep 1; done }
url=http://$(value $(at --host)):$(value $(at --port))/v1/systemone
ask='{"state":"{\"n\": 1}","questions":{"ok":{"type":"noul","instructions":"Is n one?","criteria":{"true":"It is.","false":"It is not."}}}}'
answers() { for i in {1..40}; do curl -sf -m 20 -H 'content-type: application/json' -d "$ask" $url | grep -q '"noul"' && return 0; sleep 2; done; return 1 }
setting() { curl -sf -m 20 -X PATCH -H 'content-type: application/json' -H "X-Change-Reason: the%20model%20in%20use%20changed" -d "$2" $api/api/settings/$1 > /dev/null }
was=$(value $(at --alias)); cp $plist $plist.before
/usr/libexec/PlistBuddy -c "Set :ProgramArguments:$(at -m) $model" -c "Set :ProgramArguments:$(at --alias) $name" $plist && start
if answers && setting local_answers.model "{\"value\":\"$name\"}" && setting local_answers.corrections '{"value":"{}"}'; then echo "$name is live, $was before it"; exit 0; fi
mv $plist.before $plist; start; setting local_answers.model "{\"value\":\"$was\"}"; echo "$name could not answer, $was is back"; exit 1
