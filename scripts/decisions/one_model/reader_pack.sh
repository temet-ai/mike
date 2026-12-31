#!/bin/zsh
# A trained reader as a folder the server finds by itself: reader_pack.sh <weights.safetensors> <tokenizer.json> [folder of readers]
# Beside the weights lies a .json of the same name with the encoder's config and what the reader was trained on.
# The folder is moved into place when it is complete. PYTHON names a python with coremltools, numpy and safetensors.
set -eu; setopt pipe_fail; here=${0:A:h}; weights=${1:A}; tokenizer=${2:A}; readers=${3:-~/.local/share/mike/readers}
name=${weights:t:r}; about=${weights:r}.json; python=${PYTHON:-$HOME/.local/share/mike/one-model/venv/bin/python}; kept=3
for f in $weights $about $tokenizer; do [[ -s $f ]] || { print "no $f"; exit 1 }; done
mkdir -p $readers; new=$readers/.$name.new; rm -rf $new; mkdir $new; trap 'rm -rf $new' EXIT
$python $here/reader_engine.py $weights $about $new
cp $tokenizer $new/tokenizer.json
rm -rf $readers/$name; mv $new $readers/$name
# The newest readers stay, and macOS's compiled copies of the last days: a copy that is gone is made again at the next load.
for old in $readers/*(/Nom[$((kept + 1)),-1]); do rm -rf $old; done
cache=~/Library/Caches/reader-server/com.apple.e5rt.e5bundlecache; [[ -d $cache ]] && find $cache -mindepth 2 -maxdepth 2 -type d -mtime +$kept -exec rm -rf {} + || true
print "$name is in $readers"
