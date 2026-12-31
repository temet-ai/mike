#!/bin/zsh
# Compiles the reader's server and has launchd run it: reader_install.sh <address> <port>. The new one first loads beside the one that runs, on
# port + 1000 of this machine, and takes its place when it answers there. Should it not answer in its place, the one before it comes back.
# It needs a Mac with Apple silicon, Apple's command line tools, and a reader in ~/.local/share/mike/readers (reader_pack.sh).
set -u; here=${0:A:h}; address=${1:?address}; port=${2:?port}; me=gui/$(id -u); job=ai.temet.mike.decision-reader
data=~/.local/share/mike; bin=$data/bin/reader-server; plist=~/Library/LaunchAgents/$job.plist; log=~/Library/Logs/mike-decision-reader.log
mkdir -p $data/bin $data/readers ${plist:h} ${log:h}
frameworks=(-framework Foundation -framework CoreML -framework CoreVideo -framework Accelerate -framework AudioToolbox)
clang -O3 -mcpu=native -fobjc-arc $here/reader_server.m -o $bin.new $frameworks || { rm -f $bin.new; exit 1 }
answers() { for i in {1..${WITHIN:-120}}; do curl -sf -m 2 http://$1:$2/health > /dev/null && return 0; [[ $# == 3 ]] && ! kill -0 $3 2>/dev/null && return 1; sleep 1; done; return 1 }  # the third is the process that shall answer
# The first load takes up to a minute, because macOS compiles the reader's programs. It keeps them by the name of the program that asked, so the
# trial has the same name, and it stays until the new server answers, so that macOS does not let go of them in between.
trial=$(mktemp -d); cp $bin.new $trial/reader-server
$trial/reader-server $data/readers 127.0.0.1 $((port + 1000)) >> $log 2>&1 & pid=$!
trap 'kill $pid 2>/dev/null; rm -rf $trial' EXIT
if ! answers 127.0.0.1 $((port + 1000)) $pid; then rm -f $bin.new; print "the new server does not answer on trial, so nothing was changed; its log is $log"; exit 1; fi
for f in $bin $plist; do rm -f $f.before; [[ -e $f ]] && cp -p $f $f.before; done
mv $bin.new $bin; rm -f $plist
cat > $plist <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key><string>$job</string>
	<key>ProgramArguments</key>
	<array><string>$bin</string><string>$data/readers</string><string>$address</string><string>$port</string></array>
	<key>ProcessType</key><string>Interactive</string>
	<key>RunAtLoad</key><true/>
	<key>KeepAlive</key><true/>
	<key>ThrottleInterval</key><integer>1</integer>
	<key>StandardOutPath</key><string>$log</string>
	<key>StandardErrorPath</key><string>$log</string>
</dict>
</plist>
P
# bootout and bootstrap, never kickstart: launchd refuses to start a changed program under the job it loaded before
start() { launchctl bootout $me/$job 2>/dev/null; for i in {1..30}; do launchctl bootstrap $me $plist 2>/dev/null && return 0; sleep 1; done; return 1 }
if start && answers $address $port; then rm -f $bin.before $plist.before; print "the reader answers on http://$address:$port"; exit 0; fi
print "the new server does not answer; its log is $log"; launchctl bootout $me/$job 2>/dev/null
if [[ -e $bin.before && -e $plist.before ]]; then mv $bin.before $bin; mv $plist.before $plist; start; print "the server before it is back"; else rm -f $plist; fi
exit 1
