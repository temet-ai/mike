#!/usr/bin/env bash
# model-training.sh — a compile beside the training of the decision model (scripts/decisions/one_model)
# takes the memory that the live model needs. While a deploy compiles, the training waits: the deploy
# leaves its pid in `pause`, the training saves, frees its memory and leaves `held`, and it goes on
# once `pause` is gone or that deploy has ended. A machine that trains no model has no such folder.
# Tested by scripts/test-deploy-build and scripts/decisions/one_model/test_run.py.

model_training_home() { printf '%s' "${HOME}/.local/share/mike/one-model"; }

# model_training_runs: is a training, or what follows it, running on this machine?
model_training_runs() {
    local file pid
    for file in night.pid run.pid; do
        pid="$(cat "$(model_training_home)/${file}" 2>/dev/null || true)"
        if [[ -n "${pid}" ]] && kill -0 "${pid}" 2>/dev/null; then return 0; fi
    done
    return 1
}

# model_training_pause [seconds]: returns once no training holds memory, or after that time. One that
# would start later waits too.
model_training_pause() {
    local home most="${1:-900}" from="${SECONDS}"
    home="$(model_training_home)"
    [[ -d "${home}" ]] || return 0
    rm -f "${home}/held"
    printf '%s\n' "$$" >"${home}/pause.$$" && mv "${home}/pause.$$" "${home}/pause"
    model_training_runs || return 0
    echo "==> The decision model is training here. It saves and waits until this deploy has ended"
    while model_training_runs && [[ ! -f "${home}/held" ]]; do
        if (( SECONDS - from >= most )); then
            echo "==> WARNING: the training has not made room in ${most}s; compiling beside it" >&2
            return 0
        fi
        sleep 1
    done
    echo "==> The training made room after $(( SECONDS - from ))s"
}

# model_training_go_on: the training may go on, when this process had asked it to wait.
model_training_go_on() {
    local home
    home="$(model_training_home)"
    if [[ "$(cat "${home}/pause" 2>/dev/null || true)" == "$$" ]]; then rm -f "${home}/pause"; fi
}
