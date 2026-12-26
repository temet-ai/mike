#!/usr/bin/env bash
# warm-up-decision-model.sh <port>: waits until the decision model has loaded, then asks it one short and
# one long question, so that the shaders are compiled before a caller asks. Run by mike-stack-decisions.service.
set -euo pipefail

at="http://127.0.0.1:$1"
until curl -sf -o /dev/null "${at}/health"; do sleep 0.2; done
line='A session changed a file, ran its tests and reported what it did. '
for times in 1 160; do
    state="$(printf "%.0s${line}" $(seq "${times}"))"
    curl -sf -o /dev/null --max-time 120 "${at}/v1/systemone" -H 'Content-Type: application/json' -d "{
        \"state\": \"${state}\",
        \"questions\": {
            \"a\": {\"type\": \"noul\", \"instructions\": \"Did it run its tests?\"},
            \"b\": {\"type\": \"choice\", \"instructions\": \"What did it change?\", \"criteria\": {\"file\": \"a file\", \"none\": \"nothing\"}}
        }
    }"
done
