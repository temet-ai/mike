"""The analyze step settles what the changed files settle, asks mike about the other categories and
falls back to the chat-completions classifier when mike does not decide."""

import client
import git_util
from steps import analyze

FILES = ["crates/mike/src/api/mod.rs", "scripts/deploy-proxy.sh"]


def _answers(**by_category: float) -> dict:
    return {name: {"type": "noul", "noul": p} for name, p in by_category.items()}


def _patch_git(monkeypatch) -> None:
    monkeypatch.setattr(git_util, "changed_files", lambda: FILES)
    monkeypatch.setattr(git_util, "diff_stat", lambda: "2 files changed")
    monkeypatch.setattr(git_util, "diff_full", lambda: "diff --git a b")
    monkeypatch.setattr(git_util, "changes", lambda: [("M", path) for path in FILES])
    monkeypatch.setattr(git_util, "changed_lines", lambda: {})
    monkeypatch.setattr(git_util, "head_commit", lambda: "abc1234")


def test_each_category_is_true_at_or_above_one_half(monkeypatch):
    monkeypatch.setattr(
        client,
        "decide",
        lambda state, questions, settled, commit, cut: _answers(architecture=0.9, schema=0.1, guides=0.5, ui_help=0.49),
    )
    found = analyze.classify(FILES, "stat", "diff", {})
    assert found is not None
    assert (found["architecture"], found["schema"], found["guides"], found["ui_help"]) == (
        True,
        False,
        True,
        False,
    )
    assert "2 file(s) changed" in found["summary"]


def test_a_failed_call_gives_no_classification(monkeypatch):
    monkeypatch.setattr(client, "decide", lambda state, questions, settled, commit, cut: None)
    assert analyze.classify(FILES, "stat", "diff", {}) is None


def test_a_missing_or_malformed_answer_gives_no_classification(monkeypatch):
    monkeypatch.setattr(
        client, "decide", lambda state, questions, settled, commit, cut: _answers(architecture=0.9, schema=0.1, guides=0.2)
    )
    assert analyze.classify(FILES, "stat", "diff", {}) is None
    monkeypatch.setattr(
        client,
        "decide",
        lambda state, questions, settled, commit, cut: _answers(architecture=0.9, schema=0.1, guides=0.2, ui_help=1.5),
    )
    assert analyze.classify(FILES, "stat", "diff", {}) is None


def test_run_asks_only_what_is_open_and_never_calls_the_chat_model(monkeypatch):
    _patch_git(monkeypatch)
    seen = {}

    def decide(state, questions, settled, commit, cut):
        seen.update(questions=sorted(questions), settled=settled, commit=commit, cut=cut)
        return _answers(architecture=0, guides=1)

    monkeypatch.setattr(client, "decide", decide)
    used = []
    monkeypatch.setattr(client, "went_on_with", used.append)

    def chat(*_args, **_kwargs):
        raise AssertionError("the chat model must not be called")

    monkeypatch.setattr(client, "complete", chat)
    found = analyze.run()
    assert (found["guides"], found["architecture"]) == (True, False)
    assert used == [["guides"]]
    assert seen == {
        "questions": ["architecture", "guides"],
        "settled": {"schema": False, "ui_help": False},
        "commit": "abc1234",
        "cut": [],
    }


def test_run_says_that_mike_saw_only_a_part_of_a_long_diff(monkeypatch):
    _patch_git(monkeypatch)
    monkeypatch.setattr(git_util, "diff_full", lambda: "diff --git a b\n" + "x" * 9000)
    seen = []

    def decide(state, questions, settled, commit, cut):
        seen.append((len(state["diff_head"]), cut))
        return _answers(architecture=0, guides=1)

    monkeypatch.setattr(client, "decide", decide)
    analyze.run()
    assert seen == [(6000, ["the diff to 6000 characters, shared over its files"])]


def test_nothing_is_asked_when_the_files_settle_every_category(monkeypatch):
    def decide(*_args):
        raise AssertionError("nothing is open")

    monkeypatch.setattr(client, "decide", decide)
    settled = {"architecture": False, "schema": True, "guides": False, "ui_help": False}
    found = analyze.classify(FILES, "stat", "diff", settled)
    assert {name: found[name] for name in settled} == settled


def test_run_falls_back_to_the_chat_model_and_keeps_what_the_files_settled(monkeypatch):
    _patch_git(monkeypatch)
    monkeypatch.setattr(client, "decide", lambda state, questions, settled, commit, cut: None)
    monkeypatch.setattr(
        client,
        "complete",
        lambda system, user: (
            '{"summary": "s", "architecture": true, "schema": true, "guides": false, "ui_help": false}'
        ),
    )
    found = analyze.run()
    assert found["architecture"] is True
    assert found["schema"] is False
    assert found["summary"] == "s"
