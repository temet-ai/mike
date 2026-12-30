import unittest
import live_text


class LiveText(unittest.TestCase):
    def test_state_is_written_as_mike_writes_it(self):
        state = {"zz": 1, "a": {"longer": [True, None], "b": 'x "y"\n'}, "ccc": 0.5}
        self.assertEqual(live_text.stored(state), '{"a": {"b": "x \\"y\\"\\n", "longer": [true, null]}, "zz": 1, "ccc": 0.5}')

    def test_yes_or_no_question_reads_as_in_prompt_rs(self):
        question = {"type": "noul", "instructions": "Is it done?", "criteria": {"true": "It is.", "false": "It is not."}}
        text, keys = live_text.asked("a_point", {}, question)
        self.assertEqual(text, "State:\n{}\n\nQuestion: Is it done?\nyes: It is.\nno: It is not.\n\nAnswer yes or no.")
        self.assertEqual((live_text.answer(keys, "true"), live_text.answer(keys, "maybe")), ("yes", None))

    def test_choice_lists_its_options_by_letter(self):
        question = {"type": "choice", "instructions": "Which?", "criteria": {"other": "means other", "new": "means new"}}
        text, keys = live_text.asked("a_point", {}, question)
        self.assertTrue(text.endswith("Which?\nOptions:\nA. new: means new\nB. other: means other\n\nAnswer with the letter of one option."))
        self.assertEqual((live_text.answer(keys, "other"), live_text.answer(keys, "never")), ("B", None))

    def test_long_text_loses_its_middle(self):
        cut = live_text.within({"log": "a" * 5_000 + "END"}, 1_000)
        self.assertTrue(len(cut) <= 1_000 and "END" in cut and live_text.CUT in cut)


if __name__ == "__main__":
    unittest.main()
