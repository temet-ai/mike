"""How often the model before and the new one were right on the same unseen cases: scores.json and questions.json, for mike's record of the training."""
import json, pathlib, re, sys
root = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else pathlib.Path.home()/".local/share/mike/one-model"
line = re.compile(r"^(\S+)\s+(\d+) of\s+(\d+),?\s+always the same\s+(\d+)")
scores, questions = {}, {}
for who in ("before", "after"):
    for which in ("test", "labelled"):
        for name, right, cases, same in (m.groups() for m in map(line.match, (root/f"{who}-{which}.txt").read_text().splitlines()) if m):
            if name == "ALL": scores[f"{who}_{which}"] = dict(right=int(right), cases=int(cases), always_the_same=int(same))
            else: questions.setdefault((which, name), dict(set=which, question=name, cases=int(cases), always_the_same=int(same)))[who] = int(right)
(root/"scores.json").write_text(json.dumps(scores)); (root/"questions.json").write_text(json.dumps(list(questions.values())))
print(json.dumps(scores))
