"""What one observation may be used for, from what mike has recorded about its item and its turn."""

LABEL, COMPARISON, RESEARCH, ABSTAINS, REFUSED = "label", "comparison", "research", "abstains", "refused"
CONFLICTING = "conflicting"


def targets(facts):
    if facts["target_type"] == "yes_no":
        return ["true", "false"]
    offered = facts["options"]
    if facts["target_type"] == "choice" and isinstance(offered, list) and all(isinstance(one, str) for one in offered):
        return offered
    return []


def turn_faults(one, facts):
    if not facts["turn_found"]:
        return ["no turn has this turn_id"]
    faults = []
    if not facts["turn_closed"]:
        faults.append("the turn is still open")
    if facts["turn_excluded"]:
        faults.append("the turn or its session is left out of all learning")
    if facts["is_subagent"]:
        faults.append("the turn belongs to a subagent")
    if one["basis"] == "prompt" and not facts["has_prompt"]:
        faults.append("the operator did not type the prompt of this turn; cite its closing instead")
    if one["basis"] == "closing" and not facts["has_closing"]:
        faults.append("the turn has no final reply")
    return faults


def author_faults(facts):
    if not facts["author_known"]:
        return ["mike does not know the session of the notebook"]
    if facts["author_excluded"]:
        return ["the session of the notebook is left out of all learning"]
    if facts["turn_found"] and not facts["same_project"]:
        return ["the turn is from another project than the notebook"]
    return []


def belongs(one, facts):
    if facts["point"] == "lesson_audience":
        return facts["is_recorded"]
    if facts["point"] == "turn_judge" and facts["axis"] in ("reaction", "finds_fault"):
        return facts["is_the_reply"] and one["basis"] == "prompt"
    return facts["is_recorded"] or facts["starts_later"] or facts["was_at_work"]


def item_faults(one, facts):
    if not facts["item_found"]:
        return ["no decision item has this item_id"]
    faults = []
    if facts["item_excluded"]:
        faults.append("the decision was made from a session or turn that is left out of all learning")
    offered = targets(facts)
    if not offered:
        faults.append("mike recorded no options for this decision")
    elif one["target"] is not None and one["target"] not in offered:
        faults.append("target is not one of: " + ", ".join(offered))
    if not facts["has_session"]:
        faults.append("the decision belongs to no session, so no turn can be cited for it; "
                      "leave item_id out to keep this as research")
    elif facts["turn_found"] and not facts["same_session"]:
        faults.append("the turn is from another session than the decision")
    elif facts["is_mismatched"]:
        faults.append("mike's records tie the decision to more than one session, or to a turn that is left out")
    elif facts["turn_found"] and not belongs(one, facts):
        if facts["point"] == "turn_judge" and facts["axis"] in ("reaction", "finds_fault"):
            faults.append("only a unique next operator message can establish the reaction")
        elif facts["point"] == "lesson_audience":
            faults.append("cite the turn that supplied this revision of the lesson")
        else:
            faults.append("the turn is neither recorded for the decision nor later than it")
    return faults


def why_only_compared(facts):
    # Mike works out the inputs of an old kept-back lesson again from its record.
    old = facts["is_past_hold"]
    return [reason for holds, reason in (
        (facts["is_settled"], "stronger evidence settles this decision"),
        (facts["is_reserved"], "the session is kept for tests"),
        (not (facts["has_inputs"] or old), "mike kept no inputs of this decision"),
        (facts["left_out_by"] is not None, "the item was filtered out before the decision"),
        ((facts["origin"] != "live" and not old) or facts["mode"] != "on" or facts["eligibility"] != "eligible" or not facts["was_asked"],
         "the decision was not a live, eligible one"),
    ) if holds]


def judge(one, facts, with_author=True):
    """(use, reasons). Only `label` may ever reach training, and mike's own view decides that again."""
    has_item = "item_id" in one
    faults = turn_faults(one, facts) + (author_faults(facts) if with_author else [])
    faults += item_faults(one, facts) if has_item else []
    if faults:
        return REFUSED, faults
    if not has_item:
        return RESEARCH, []
    if one["target"] is None:
        return ABSTAINS, []
    reasons = why_only_compared(facts)
    return (COMPARISON, reasons) if reasons else (LABEL, [])
