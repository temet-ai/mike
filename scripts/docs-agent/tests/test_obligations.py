"""What the changed files settle on their own, and what a long diff still shows."""

import git_util
import obligations

NOTHING = {"architecture": False, "schema": False, "guides": False, "ui_help": False}


def test_a_category_with_nothing_in_its_scope_is_settled_as_no():
    assert obligations.settled([("M", "README.md")]) == NOTHING


def test_an_added_or_removed_contract_is_settled_as_yes():
    cases = {
        "schema": ("A", "crates/mike-base/src/store/persistence/migrations/2027_x.sql"),
        "ui_help": ("D", "frontend/src/routes/old/+page.svelte"),
        "guides": ("A", "scripts/build-ahead"),
        "architecture": ("A", "crates/mike/src/project_pairs/part.rs"),
    }
    for category, change in cases.items():
        assert obligations.settled([change])[category] is True, category


def test_a_change_inside_a_scope_is_left_open():
    settled = obligations.settled(
        [("M", "crates/mike/src/lib.rs"), ("M", "scripts/build-ahead"), ("M", "frontend/src/routes/+page.svelte")]
    )
    assert settled == {"schema": False}


def test_a_long_first_file_leaves_room_for_the_others():
    long, short = "diff --git a b\n" + "x" * 9000, "diff --git c d\n+one line\n"
    shown = git_util.shared_out(long + "\n" + short, 600)
    assert shown.endswith(short)
    assert len(shown) <= 600
    assert git_util.shared_out(short, 600) == short


def test_numbers_count_the_code_of_a_category_and_not_the_documents_beside_it():
    changes = [
        ("A", "crates/mike/src/new.rs"),
        ("M", "crates/mike/src/old_tests.rs"),
        ("M", "scripts/build-ahead"),
        ("M", "docs/ARCHITECTURE.md"),
    ]
    lines = {"crates/mike/src/new.rs": 20, "crates/mike/src/old_tests.rs": 10, "scripts/build-ahead": 10, "docs/ARCHITECTURE.md": 500}
    found = obligations.numbers(changes, lines)
    assert found["architecture"]["share_of_change"] == 0.75
    assert (found["architecture"]["new_files"], found["architecture"]["test_files"]) == (0.5, 0.5)
    assert found["guides"]["contract_files"] == 1.0
    assert found["schema"]["share_of_change"] == 0.0
    without = obligations.numbers(changes[:-1], lines)
    assert found == without
