#!/usr/bin/env bash
# warm-up-decision-model.sh <port>: waits until the decision model has loaded, then asks it once in every
# shape mike uses: 1 to 12 questions, short to long facts, yes or no and a choice. The graphics driver
# translates a program when a shape needs it for the first time, and everything on the card waits for that,
# up to four seconds. With all shapes asked here, no caller waits for it (#1067). It takes 12 seconds, and
# about 20 after a driver update. Run by mike-stack-decisions.service.
set -euo pipefail

at="http://127.0.0.1:$1"
until curl -sf -o /dev/null "${at}/health"; do sleep 0.2; done
line='A session changed a file, ran its tests and reported what it did. '
yes_or_no='"type": "noul", "criteria": {"true": "It is about the same tool.", "false": "It is about something else."}'
options=''
for option in 1 2 3 4 5 6 7 8 9; do options+="${options:+, }\"o${option}\": \"option number ${option}\""; done

ask() { # lines of facts, questions, kind
    local state questions='' n
    state="$(printf "%.0s${line}" $(seq "$1"))"
    for n in $(seq "$2"); do
        questions+="${questions:+, }\"q${n}\": {$3, \"instructions\": \"Is lesson ${n} about the work in the task?\"}"
    done
    curl -sf -o /dev/null --max-time 120 "${at}/v1/systemone" -H 'Content-Type: application/json' \
        -d "{\"state\": \"${state}\", \"questions\": {${questions}}}"
}

for lines in 3 12 30 60 110 170; do
    for questions in 1 2 3 4 5 6 8 10 12; do ask "${lines}" "${questions}" "${yes_or_no}"; done
    for questions in 1 5; do ask "${lines}" "${questions}" "\"type\": \"choice\", \"criteria\": {${options}}"; done
done
