"""Reconcile source question versions with the decision register used by Mike's live view."""
import argparse
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
REGISTRY = ROOT / "crates/mike-base/src/llm/decisions/registry.rs"
CONTRACT = re.compile(r'point!\(\s*"(?P<name>\w+)",\s*\w+,\s*&\[(?P<variants>[^]]+)\]')
QUESTION = r'const [A-Z_]*(SET|VERSION): &str = "[a-z0-9_]+_v[0-9]+";'


def declared(points):
    lines = subprocess.run(
        ["rg", "--no-filename", "--glob", "*.rs", "--glob", "!*test*.rs", QUESTION,
         *sorted(ROOT.glob("crates/mike*/src"))],
        check=True, text=True, stdout=subprocess.PIPE).stdout.splitlines()
    versions = {name: set() for name in points}
    for line in lines:
        name = line.split('"')[1]
        owner = max((p for p in points if name.startswith(p + "_")), key=len, default=None)
        if name.startswith("correction_link_"):
            owner = "correction_classifier"
        if name.startswith("lesson_step_"):
            owner = "lesson_supply"
        if owner is not None:
            versions[owner].add(name)
        elif "VERSION:" not in line:
            raise ValueError(f"no registered owner of {name}")
    external = ROOT / "crates/mike-features/src/api/decisions_ask.rs"
    api = external.read_text()
    names = dict(re.findall(r'const (\w+): &str = "(\w+)";', api))
    constants = api.split("const EXTERNAL_POINTS:", 1)[1].split("=", 1)[1].split(";", 1)[0]
    exposed = set()
    for key, variant in re.findall(r'\((\w+|"\w+"),\s*"(\w+)"\)', constants):
        point = key.strip('"') if key.startswith('"') else names[key]
        versions[point].add(variant)
        exposed.add((point, variant))
    client = (ROOT / "scripts/docs-agent/client.py").read_text()
    values = dict(re.findall(r'^DECISIONS_(\w+) = "(\w+)"', client, re.MULTILINE))
    if (values["POINT"], values["QUESTION_SET"]) not in exposed:
        raise ValueError("the docs agent asks a question that the API does not accept")
    lessons = ROOT / "crates/mike-lessons/src/lesson_use/sync.rs"
    for variant in re.findall(r'pub const VARIANT: &str = "(\w+)";', lessons.read_text()):
        versions["lesson_supply"].add(variant)
    return versions


def main(refresh):
    text = REGISTRY.read_text()
    points = {m["name"]: set(re.findall(r'"(\w+)"', m["variants"]))
              for m in CONTRACT.finditer(text)}
    if not points:
        raise ValueError("could not parse decision register")
    found = declared(points)
    missing = [p for p, versions in found.items() if not versions]
    if missing:
        raise ValueError(f"no question set declared for {missing}")
    stale = [p for p in points if points[p] != found[p]]
    for p in stale:
        print(f"{p}  {sorted(points[p])} -> {sorted(found[p])}")
    if stale and refresh:
        def replace(match):
            p = match["name"]
            if p not in stale:
                return match.group()
            names = ", ".join(f'"{v}"' for v in sorted(found[p]))
            return match.group().replace(match["variants"], names)
        REGISTRY.write_text(CONTRACT.sub(replace, text))
        subprocess.run(["rustfmt", "--edition", "2024", str(REGISTRY)], check=True)
    elif stale:
        raise SystemExit("run with --refresh and review the affected point contracts")
    print(len(points), "points,", sum(map(len, found.values())), "versions of rules and question sets")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--refresh", action="store_true")
    main(parser.parse_args().refresh)
