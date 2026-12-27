use super::only_computes;
use crate::dossier::turn_receipts::steps::steps;

fn computes(command: &str) -> bool {
    let steps = steps(command).unwrap_or_default();
    let python = steps
        .iter()
        .find(|step| step.words.iter().any(|word| word.starts_with("python")));
    python.is_some_and(|step| only_computes(command, &step.words))
}

#[test]
fn a_script_of_plain_modules_only_computes() {
    for command in [
        "python3 - <<'PY'\nimport json, re\nfrom pathlib import Path\nprint(json.dumps({}))\nPY",
        "python3 -c 'import sys; print(sys.version)'",
        "python3 <<PY\nprint(1 + 1)\nPY",
        "cat a.json | python3 -c 'import json as j, sys; print(j.load(sys.stdin))'",
    ] {
        assert!(computes(command), "{command}");
    }
}

#[test]
fn a_script_that_could_start_anything_does_not() {
    for command in [
        "python3 ship.py",
        "python3 -m http.server",
        "cat ship.py | python3 -",
        "cat ship.py | python3",
        "python3 -c 'import subprocess; subprocess.run([])'",
        "python3 -c 'import os; os.system(\"git push\")'",
        "python3 -c 'from os import system; system(\"x\")'",
        "python3 -c '__import__(\"subprocess\").run([])'",
        "python3 -c 'import helper'",
        "python3 -c 'import json, helper'",
        "python3 -c 'exec(open(\"ship.py\").read())'",
        "python3 -c \"print($(git push))\"",
        "python3 - <<'PY'\nimport requests\nPY",
        "python3 - <<'PY'\nprint(1)\nPY\npython3 ship.py",
    ] {
        assert!(!computes(command), "{command}");
    }
}
