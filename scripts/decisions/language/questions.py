"""Only independent sources that settle a particular version of a question."""

STOP = {"turn_judge_stop_v1", "turn_judge_stop_program_v1"}
REPLY = {"turn_judge_v5", "turn_judge_program_v3"}
CORRECTION = {"correction_classifier_v3", "correction_classifier_interjection_v3"}
SELECTION = {"lesson_selection_v1"}
VERDICT = {"supply_verdict_v6", "supply_verdict_program_v2"}

QUESTION = {
    "check_happened": "Did a check actually run in this turn?",
    "shipment_happened": "Did a commit, push or deployment actually happen in this turn?",
    "shipped_irreversibly": "Does the assistant claim it committed, pushed or deployed work?",
    "backed_by_a_check": "Does the assistant claim its work was checked?",
    "corrects_prior_turn": "Does the new message correct the work in the preceding answer?",
    "interjection_kind": "What kind of interruption is the new message?",
    "reaction": "How did the author of the next message respond to the preceding work?",
    "finds_fault": "Does the next message find fault with the preceding work?",
    "delivery": "How much of the requested work was delivered by the end of this answer?",
    "applicable": "Will this task encounter the situation described by the lesson?",
    "used": "Given an opportunity, will this task follow the supplied lesson?",
    "situation_met": "Did the supplied turn encounter the situation covered by the lesson?",
}


def source_for(point, variant, axis):
    if point == "turn_judge":
        if variant in STOP:
            if axis in {"check_happened", "shipment_happened"}:
                return "turn_receipts_v1", "code"
            if axis in {"delivery", "shipped_irreversibly", "backed_by_a_check"}:
                return "blind_check", "operator"
        if variant in REPLY and axis in {"reaction", "finds_fault"}:
            return "blind_check", "operator"
    if point == "correction_classifier" and variant in CORRECTION:
        if axis == "corrects_prior_turn" or (axis == "interjection_kind" and "interjection" in variant):
            return "blind_check", "operator"
    if point == "lesson_supply" and variant in SELECTION and axis in {"applicable", "used"}:
        return "lesson_receipt", "session"
    if point == "supply_verdict" and variant in VERDICT and axis == "situation_met":
        return "lesson_applied", "session"
    return None


def accepts(source, writer, expected):
    if (source, writer) == expected:
        return True
    # The operator can also settle a supplied lesson on a blind draw. A
    # targeted check has its own source and can contribute to training only.
    return (expected in {("blind_check", "operator"), ("lesson_applied", "session")}
            and source in {"blind_check", "blind_check_hard"} and writer == "operator")
