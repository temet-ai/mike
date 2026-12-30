#!/bin/zsh
# The best version as a file the live server can load: pack.sh <name>, for example mike-decisions-3
set -e; cd ~/.local/share/mike/one-model; name=$1; live=~/.local/share/mike/models/qwen3-4b-decisions-2-one-sheet.gguf; bin=~/.local/share/mike/llama.cpp/b13721
venv/bin/python fuse.py best fused
tools/venv/bin/python tools/llama.cpp/convert_hf_to_gguf.py fused --outtype f16 --outfile $name-f16.gguf > pack.log 2>&1; rm -r fused
$bin/llama-quantize $name-f16.gguf $name-plain.gguf Q4_K_M >> pack.log 2>&1; rm $name-f16.gguf
PYTHONPATH=tools/llama.cpp/gguf-py tools/venv/bin/python - $live > template.txt <<'P'
import sys; from gguf import GGUFReader
print(GGUFReader(sys.argv[1]).fields["tokenizer.chat_template.systemone"].contents(), end="")
P
PYTHONPATH=tools/llama.cpp/gguf-py tools/venv/bin/python - $name-plain.gguf ~/.local/share/mike/models/$name.gguf template.txt <<'P'
import sys, gguf
from gguf.scripts.gguf_new_metadata import copy_with_new_metadata, MetadataDetails
src, dst, text = sys.argv[1:]; r = gguf.GGUFReader(src); arch = r.fields["general.architecture"].contents(); w = gguf.GGUFWriter(dst, arch=arch, endianess=r.endianess)
s = gguf.GGUFValueType.STRING
copy_with_new_metadata(r, w, {"qwen3.decision.type": MetadataDetails(s, "lfm2-d1"), "tokenizer.chat_template.systemone": MetadataDetails(s, open(text).read())}, [])
P
rm $name-plain.gguf template.txt; ls -la ~/.local/share/mike/models/$name.gguf
