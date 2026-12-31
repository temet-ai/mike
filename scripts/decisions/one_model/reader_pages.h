// What mike sends the reader's server, and the checks on it. Plain C, so that test_reader_pages.py can run it anywhere.
//
// A request is numbers of 4 bytes, low byte first:
//   how many pages; for each page: how many shared tokens, how many parts, the shared tokens;
//   for each part: how many tokens, marks and questions, then the tokens, the marks and the questions.
// A mark is the place, counted inside its part, of an answer that differs from call to call.
// The reply has, for each question in the order they came: how many answers, and the share of each (4-byte floats).
#pragma once
#include <stddef.h>
#include <stdint.h>

enum {
  VOCAB = 50368,
  MOST_TOKENS = 1024,  // on a page
  MOST_PARTS = 6,      // on a page
  MOST_ASKS = 512,     // on a page
  MOST_PAGES = 64,
  MOST_BYTES = 1 << 20,  // of a request, and of a reply
};

typedef struct {
  const uint32_t *ids, *marks, *asks;
  uint32_t tokens, marked, asked;
} Part;

typedef struct {
  const uint32_t *shared;
  uint32_t tokens, parts;  // tokens of the shared text
  uint32_t length, asked;  // of the whole page
  Part part[MOST_PARTS];
} Page;

typedef struct {
  const uint32_t *words;
  size_t left;
} Words;

static const uint32_t *take(Words *w, size_t n) {
  if (n > w->left) return NULL;
  const uint32_t *at = w->words;
  w->words += n;
  w->left -= n;
  return at;
}

static int all_below(const uint32_t *x, uint32_t n, uint32_t limit) {
  for (uint32_t i = 0; i < n; i++)
    if (x[i] >= limit) return 0;
  return 1;
}

/// Reads the next page. Gives NULL when it is sound, else what is wrong with it.
/// `answers` holds how many answers each question has, and 0 where they are marked in the text.
/// `room` is what is left for the reply, in bytes, and goes down by what this page's shares take.
static const char *next_page(Words *w, Page *p, const int *answers, uint32_t questions, size_t *room) {
  static const char *cut = "the request is cut off", *range = "a number is out of range", *full = "a page holds at most 6 parts and 1024 tokens";
  const uint32_t *head = take(w, 2);
  if (!head) return cut;
  p->tokens = p->length = head[0];
  p->parts = head[1];
  p->asked = 0;
  if (p->tokens > MOST_TOKENS || p->parts > MOST_PARTS) return full;
  if (!(p->shared = take(w, p->tokens))) return cut;
  if (!all_below(p->shared, p->tokens, VOCAB)) return range;
  for (uint32_t k = 0; k < p->parts; k++) {
    Part *t = &p->part[k];
    const uint32_t *n = take(w, 3);
    if (!n) return cut;
    t->tokens = n[0], t->marked = n[1], t->asked = n[2];
    if (t->tokens < 1 || t->marked > MOST_TOKENS || t->asked > MOST_ASKS) return range;
    if (t->tokens > MOST_TOKENS || (p->length += t->tokens) > MOST_TOKENS) return full;
    if (!(t->ids = take(w, t->tokens)) || !(t->marks = take(w, t->marked)) || !(t->asks = take(w, t->asked))) return cut;
    if (!all_below(t->ids, t->tokens, VOCAB) || !all_below(t->marks, t->marked, t->tokens) || !all_below(t->asks, t->asked, questions)) return range;
    if ((p->asked += t->asked) > MOST_ASKS) return range;
    for (uint32_t i = 0; i < t->asked; i++) {
      size_t bytes = 4 + 4 * (size_t)(answers[t->asks[i]] ? answers[t->asks[i]] : (int)t->marked);
      if (bytes > *room) return range;
      *room -= bytes;
    }
  }
  return NULL;
}
