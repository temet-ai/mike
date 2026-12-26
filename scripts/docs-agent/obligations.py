"""What the changed files alone say about each documentation category.

A category is settled when no model could add anything: nothing in its scope changed, so its step
would have nothing to read, or a contract its documentation lists was added or removed. The rest is
left open and asked about."""

import math
import re

SCOPES = {
    "architecture": re.compile(r"^crates/"),
    "schema": re.compile(r"/migrations/[^/]+\.sql$"),
    "guides": re.compile(r"^(scripts/|Makefile$|\.cargo/)"),
    "ui_help": re.compile(r"^frontend/src/routes/"),
}

# Adding or removing one of these changes a list that the documentation keeps.
CONTRACTS = {
    "architecture": re.compile(r"^crates/[^/]+/(Cargo\.toml|src/(.*/)?part\.rs)$"),
    "schema": SCOPES["schema"],
    "guides": re.compile(r"^scripts/[\w-]+$"),
    "ui_help": re.compile(r"^frontend/src/routes/(.*/)?\+page\.svelte$"),
}


def settled(changes: list[tuple[str, str]]) -> dict[str, bool]:
    """Category to yes or no for each category the (status, path) pairs settle."""
    found = {}
    for category, scope in SCOPES.items():
        if not any(scope.search(path) for _, path in changes):
            found[category] = False
        elif any(status in "AD" and CONTRACTS[category].search(path) for status, path in changes):
            found[category] = True
    return found


_TEST = re.compile(r"(^|/)(tests?|stories)(/|\.|_)|_tests?\.rs$|\.(test|stories)\.")


def numbers(changes: list[tuple[str, str]], lines: dict[str, int]) -> dict[str, dict[str, float]]:
    """Category to what a fitted model reads about the change: counts of files and lines, no text.

    Documentation that the change already edits is left out. It would give the answer away."""
    code = [(status, path) for status, path in changes if not path.endswith(".md")]
    total = sum(lines.get(path, 0) for _, path in code)
    found = {}
    for category, scope in SCOPES.items():
        inside = [(status, path) for status, path in code if scope.search(path)]
        count, size = len(inside), sum(lines.get(path, 0) for _, path in inside)
        parts = max(count, 1)
        found[category] = {
            "files": math.log1p(count),
            "lines": math.log1p(size),
            "share_of_change": size / total if total else 0.0,
            "new_files": sum(status == "A" for status, _ in inside) / parts,
            "removed_files": sum(status == "D" for status, _ in inside) / parts,
            "test_files": sum(bool(_TEST.search(path)) for _, path in inside) / parts,
            "contract_files": sum(bool(CONTRACTS[category].search(path)) for _, path in inside) / parts,
        }
    return found
