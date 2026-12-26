import unittest

from edit_replay import examples, split


def event(n, actor, at, known, edit=True, path="file", machine="host", family=None):
    return dict(id=n, family=family or actor, machine_uuid=machine, project_id="project",
                started=at, known=known, edit=str(int(edit)), session_id=actor,
                path=path, folder="folder")


class ReplayTest(unittest.TestCase):
    def test_late_receipt_cannot_inform_an_earlier_decision(self):
        prior = event(1, "peer", 0, 1, False)
        hidden = event(2, "author", 2, 8, False)
        target = event(3, "author", 5, 10)
        later = event(4, "author", 9, 11)
        first, second = examples([later, target, hidden, prior])
        self.assertEqual(first.features.tolist(), next(examples([prior, target])).features.tolist())
        self.assertEqual(first.target, len(first.features) - 1)
        self.assertEqual(second.target, 0)

    def test_only_prior_activity_on_same_machine_inside_window(self):
        rows = [event(1, "other", 10, 15, False, machine="elsewhere"),
                event(2, "old", 1, 2, False),
                event(3, "actor", 605, 615)]
        self.assertEqual(list(examples(rows)), [])

    def test_sibling_or_not_yet_known_target_is_held_back(self):
        rows = [event(1, "other", 0, 1, False),
                event(2, "train", 10, 11),
                event(3, "sibling", 11, 12, family="parent"),
                event(4, "late", 12, 20),
                event(5, "child", 20, 21, family="parent")]
        train, test = split(list(examples(rows)), 20)
        self.assertEqual([r.family for r in train], ["train"])
        self.assertEqual([r.family for r in test], ["parent"])
