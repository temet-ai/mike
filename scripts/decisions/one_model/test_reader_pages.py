import ctypes, pathlib, shutil, struct, subprocess, tempfile, unittest

try: import numpy as np, reader_exam
except ImportError: np = None

HERE = pathlib.Path(__file__).parent
CODE = '''
#include "reader_pages.h"
const char *check(const uint32_t *words, size_t n, size_t room, uint32_t *seen) {
  static const int answers[3] = {2, 5, 0};  // the third question's answers are marked in the text
  if (!n) return "empty";
  Words w = {words + 1, n - 1};
  for (uint32_t i = 0; i < words[0]; i++) {
    Page p;
    const char *wrong = next_page(&w, &p, answers, 3, &room);
    if (wrong) return wrong;
    seen[0]++, seen[1] += p.parts, seen[2] += p.length, seen[3] += p.asked;
  }
  return 0;
}
'''
CUT, RANGE, FULL = "the request is cut off", "a number is out of range", "a page holds at most 6 parts and 1024 tokens"


def written(*pages):
    words = [len(pages)]
    for shared, parts in pages:
        words += [len(shared), len(parts), *shared]
        for ids, marks, asks in parts: words += [len(ids), len(marks), len(asks), *ids, *marks, *asks]
    return words


@unittest.skipUnless(shutil.which("cc"), "needs a C compiler")
class Pages(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        folder = tempfile.TemporaryDirectory(); cls.addClassCleanup(folder.cleanup); at = pathlib.Path(folder.name); (at / "check.c").write_text(CODE)
        subprocess.run(["cc", "-shared", "-fPIC", "-Wall", "-Werror", "-I", HERE, at / "check.c", "-o", at / "check.so"], check=True)
        cls.check = ctypes.CDLL(str(at / "check.so")).check; cls.check.restype = ctypes.c_char_p; cls.check.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_size_t, ctypes.c_void_p]

    def read(self, words, room=1 << 20):
        body = ctypes.create_string_buffer(struct.pack(f"<{len(words)}I", *words)); seen = (ctypes.c_uint32 * 4)(); wrong = self.check(body, len(words), room, seen)
        return wrong.decode() if wrong else tuple(seen)

    def test_pages_with_and_without_a_shared_text(self):
        self.assertEqual(self.read(written(([1, 2, 3], [([4, 5], [1], [0, 2]), ([6], [], [1])]), ([], [([7, 8], [], [0])]))), (2, 3, 8, 4))
        self.assertEqual(self.read(written()), (0, 0, 0, 0))

    def test_a_request_cut_off_anywhere_is_refused(self):
        whole = written(([1, 2, 3], [([4, 5], [1], [0, 2]), ([6], [], [1])]))
        for n in range(1, len(whole)): self.assertEqual(self.read(whole[:n]), CUT, n)

    def test_numbers_out_of_range_are_refused(self):
        for part in (([50368], [], [0]), ([1], [1], [2]), ([1], [], [3]), ([], [], [0])): self.assertEqual(self.read(written(([], [part]))), RANGE)
        self.assertEqual(self.read(written(([50368], []))), RANGE)

    def test_a_page_that_is_too_full_is_refused(self):
        self.assertEqual(self.read(written(([1] * 24, [([1] * 1000, [], [0])]))), (1, 1, 1024, 1))
        for page in (([1] * 25, [([1] * 1000, [], [0])]), ([], [([1], [], [])] * 7), ([1] * 1025, [])): self.assertEqual(self.read(written(page)), FULL)
        self.assertEqual(self.read([1, 0, 1, 4294967295, 0, 0]), FULL); self.assertEqual(self.read([1, 0, 1, 1, 4294967295, 0]), RANGE)

    @unittest.skipIf(np is None, "needs numpy")
    def test_every_case_of_an_exam_is_a_request_the_server_takes(self):
        r = np.random.default_rng(3); w = lambda *shape: r.standard_normal(shape) / 6; config = dict(hidden_size=32, num_attention_heads=2, num_hidden_layers=2, global_attn_every_n_layers=2, local_attention=16, global_rope_theta=160000.0, local_rope_theta=10000.0)
        weights = {"emb.weight": w(300, 32), "asks": w(3, 2, 32), "look.weight": w(32, 32), "pool.weight": w(32, 192), "pool.bias": w(32), "answers": w(3, 5, 32), "lean": w(3, 5), "mark.weight": w(32, 64), "mark.bias": w(32), "marked": w(3, 32), "emb_norm.weight": w(32) + 1, "norm.weight": w(32) + 1}
        for n in range(2): weights |= {f"layers.{n}.{k}.weight": v for k, v in dict(Wqkv=w(96, 32), Wo=w(32, 32), Wi=w(96, 32), Wm=w(32, 48), mlp_norm=w(32) + 1, attn_norm=w(32) + 1).items()}
        with tempfile.TemporaryDirectory() as folder:
            reader_exam.write(weights, dict(config=config, questions=["a/b", "a/c", "a/d"], answers={"a/b": ["y", "n"], "a/c": list("vwxyz")}, dynamic=["a/d"]), pathlib.Path(folder)); exam = np.fromfile(pathlib.Path(folder) / "exam.u32", "<u4")
        at, many = 0, []
        while at < len(exam):
            asked = exam[at + 1:at + 1 + exam[at]]; at += 1 + len(asked); reply = exam[at + 1:at + 1 + exam[at]]; at += 1 + len(reply); seen = self.read(asked.tolist()); i = 0; self.assertIsInstance(seen, tuple, seen); before = len(many)
            while i < len(reply): n = int(reply[i]); shares = reply[i + 1:i + 1 + n].view("<f4"); self.assertAlmostEqual(float(shares.sum()), 1, 5); many.append(n); i += 1 + n
            self.assertEqual(len(many) - before, seen[3])
        self.assertEqual(at, len(exam)); self.assertEqual(set(many), {2, 5, 3})

    def test_a_reply_never_outgrows_its_room(self):
        page = written(([], [([1, 2, 3], [0, 1, 2], [0, 1, 2])]))  # 2, 5 and 3 shares
        self.assertEqual(self.read(page, 12 + 24 + 16), (1, 1, 3, 3)); self.assertEqual(self.read(page, 12 + 24 + 15), RANGE)


if __name__ == "__main__": unittest.main()
