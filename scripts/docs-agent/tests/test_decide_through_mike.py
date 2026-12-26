"""client.decide asks through mike's decisions route so every call is
recorded, and gives None whenever mike did not decide."""

import httpx

import client

_decide = client.decide


class _Reply:
    def __init__(self, status: int, body):
        self.status_code = status
        self.is_success = 200 <= status < 300
        self._body = body
        self.text = str(body)

    def json(self):
        return self._body


def _post_answering(seen: list, status: int, body):
    def post(url, json, timeout):
        seen.append((url, json))
        return _Reply(status, body)

    return post


def test_an_answer_from_mike_is_returned_and_names_the_point_and_the_change(monkeypatch):
    seen: list = []
    answers = {"schema": {"type": "noul", "noul": 0.8}}
    monkeypatch.setattr(
        httpx, "post", _post_answering(seen, 200, {"decided_by": "model", "answered_by": "local/small-1", "record_id": 7, "answers": answers})
    )
    assert _decide({"changed_files": []}, {"schema": {}}, {"guides": False}, "abc1234") == answers
    url, sent = seen[0]
    assert url.endswith("/api/decisions/ask")
    assert sent["point"] == "docs_agent"
    assert sent["question_set"] == "docs_agent_v1"
    assert sent["state"] == {"changed_files": []}
    assert (sent["settled"], sent["commit"]) == ({"guides": False}, "abc1234")


def test_the_layer_off_gives_no_answers(monkeypatch):
    monkeypatch.setattr(httpx, "post", _post_answering([], 200, {"decided_by": "off", "answers": None}))
    assert _decide({}, {}) is None


def test_a_refused_or_failed_call_gives_no_answers(monkeypatch):
    monkeypatch.setattr(httpx, "post", _post_answering([], 502, {"error": "failed"}))
    assert _decide({}, {}) is None


def test_mike_not_running_gives_no_answers(monkeypatch):
    def post(url, json, timeout):
        raise httpx.ConnectError("refused")

    monkeypatch.setattr(httpx, "post", post)
    assert _decide({}, {}) is None


def test_the_run_that_asked_is_the_one_that_says_what_it_went_on_with(monkeypatch):
    seen: list = []
    monkeypatch.setattr(httpx, "post", _post_answering(seen, 200, {"decided_by": "off"}))
    _decide({}, {})
    client.went_on_with(["architecture"])
    client.went_on_with([])
    asked, used = seen
    assert used[0].endswith("/api/decisions/ask/used")
    assert used[1] == {"run": asked[1]["run"], "categories": ["architecture"]}


def test_mike_not_running_does_not_stop_the_update(monkeypatch):
    def post(url, json, timeout):
        raise httpx.ConnectError("refused")

    monkeypatch.setattr(httpx, "post", post)
    client.went_on_with(["schema"])
