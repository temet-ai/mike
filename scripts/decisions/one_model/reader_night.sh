#!/bin/zsh
# One training of the reader: it learns every question anew from what is known now, and the server takes it over by itself (#1067).
# nightly.sh runs it every hour, when the larger model's training has ended, however it ended. It learns again when the last time is over four hours ago, and goes on when it was cut off.
# It needs the server (reader_install.sh) and a practised encoder in reader/encoder. A machine without them has nothing to do here.
set -u; here=${0:A:h}; home=~/.local/share/mike/one-model; mike=${MIKE_BIN:-$(command -v mike || echo ~/.local/bin/mike)}; reader=$home/reader; days=${READER_DAYS:-14}
plist=~/Library/LaunchAgents/ai.temet.mike.decision-reader.plist
[[ -f $plist && -s $reader/encoder/encoder.safetensors ]] || { rm -f $reader/going; exit 0 }
cd $home || exit 1; say() { print -r -- "$(date '+%H:%M:%S') reader: $*" | tee -a run.log }
done=($reader/done(Nmh-4)); [[ ! -f $reader/going && -n $done ]] && exit 0
[[ -f $reader/going ]] || { date -u +%Y-%m-%dT%H:%M:%SZ > $reader/going; rm -f $reader/trained }
began=$(<$reader/going); name=reader-${${began[1,16]}//[-T:]/}; out=$reader/$name
# The figures in the folder are those of the last training that went well, and the next lessons are chosen by them. A failed one is recorded without any.
failed() { say "$1"; mkdir -p $reader/failed; cp $reader/going $reader/failed/; $mike decisions model-run --folder $reader/failed --failed "$name: $1"; rm -f $reader/going; touch $reader/done; exit 1 }
if [[ ! -f $reader/trained ]]; then
  rm -f $reader/calls.jsonl
  (umask 077; $mike decisions calls --days $days --each 500 --and $reader/taught.jsonl --out $reader/calls.jsonl) 2>> run.err || failed "the past calls could not be read"
  (umask 077; venv/bin/python $here/reader_teach.py . ~/Library/LaunchAgents/ai.temet.mike.local-judge.plist) > $reader/teach.log 2>> run.err && say "the larger model answered $(<$reader/teach.log) to teach" || say "the larger model taught nothing: $(tail -1 run.err)"
  told=$(umask 077; venv/bin/python $here/reader_cases.py . $mike $reader/encoder/tokenizer.json 2>> run.err) || failed "its cases could not be written: $(tail -1 run.err)"
  say "learns from $told"
  caffeinate -i venv/bin/python -u $here/reader_train.py $reader/encoder $reader $out > $reader/train.log 2>> run.err || failed "its training failed: $(tail -1 run.err)"
  touch $reader/trained
fi
PYTHON=$reader/venv/bin/python zsh $here/reader_pack.sh $out.safetensors $reader/encoder/tokenizer.json >> $reader/pack.log 2>&1 || failed "it could not be packed: $(tail -1 $reader/pack.log)"
# The server finds it within five seconds and leaves it out when it fails its exam. The first load can take over four minutes.
served() { venv/bin/python -c 'import json, plistlib, sys, urllib.request as u; _, _, address, port = plistlib.load(open(sys.argv[1], "rb"))["ProgramArguments"]; print(json.load(u.urlopen(f"http://{address}:{port}/reader", timeout=5))["name"])' $plist 2>/dev/null }
for i in {1..${WITHIN:-900}}; do [[ $(served) == $name ]] && break; sleep 1; done
[[ $(served) == $name ]] || failed "the server does not take it, and goes on with the one before"
say "$name is live: $(tail -1 $reader/train.log)"
$mike decisions model-run --folder $reader --name $name --went live || { say "$name could not be recorded, it is tried again in the next hour"; exit 1 }
rm -f $reader/going $reader/trained $reader/calls.jsonl $reader/data.jsonl; touch $reader/done
for old in $reader/reader-*.json(NOm[1,-4]); do rm -f $old ${old:r}.safetensors; done
