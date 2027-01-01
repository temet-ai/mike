// Runs mike's small reader on the Neural Engine of a Mac: mike sends token numbers and gets shares back.
//
//   POST /read      a request as reader_pages.h describes it; the header x-reader names the reader that shall answer.
//                   With the header "x-lane: waited" its pages go before those of every request without it
//   GET /reader     what the newest reader knows (its reader.json)
//   GET /tokenizer  the newest reader's tokenizer
//   GET /health
//
// Every reply names the newest reader in x-newest; a reply to /read has the time spent here in x-read-ms.
// The folder of readers holds one folder for each, written by reader_pack.sh. The two newest stay loaded and a new one
// is found within five seconds, so a change of reader costs no call anything.
//
// Five things make a call quick after a pause, and calls nearly always come after a pause:
//   - macOS lets a thread that has slept go on on a slow core at under 1 GHz. What Core ML does on the processor for a
//     call then takes 0.8 ms and not 0.1. A user-interactive thread in a work interval with a deadline gets a fast core.
//   - While every core sleeps macOS slows the chip, and the engine with it: 512 tokens take 3.4 ms, and 5.6 in one of 20
//     calls. One core that is kept busy while a request is answered makes that 2.3 and 2.4.
//   - Other programs use the engine too, macOS's own photo analysis for one, and it takes the page of the more important
//     thread first. A real-time thread counts as unimportant there: beside a busy program a page took 15 ms from one, and
//     110 at worst. From a user-interactive thread it took 1.2, and 1.7 at worst.
//   - The engine's own controller switches off after five seconds without work, and the next call waits 20 ms for it.
//   - What macOS holds ready for a program goes after ten seconds without use, and its next call takes 1.5 ms longer.
//     So each program that has not run for eight seconds reads a small page.
// Ten minutes after the last call this stops until the next one.
// A sixth is up to the machine that asks: a Mac's Wi-Fi radio naps between packets, and a request then waits up to
// 100 ms at the router. macOS lets no background program send to the local network unasked, so the asking side keeps it up.
//
// A reader brings an exam (reader_exam.py). It is taken when the reader is loaded, and one that fails it twice is left out,
// so the one before it goes on. While the server runs it takes a case every ten seconds, and ends when a share is wrong
// twice: launchd starts it again at once, and it loads everything anew.
//
// reader_install.sh compiles it and has launchd run it: reader-server <folder of readers> <address> <port>
#import <Accelerate/Accelerate.h>
#import <AudioToolbox/AudioWorkInterval.h>
#import <CoreML/CoreML.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>
#include <arpa/inet.h>
#include <mach/mach_time.h>
#include <netinet/tcp.h>
#include <os/lock.h>
#include <os/workgroup.h>
#include <pthread.h>
#include <stdatomic.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>

#include "reader_pages.h"

// A row of the engine's input, one for each token, holds a word vector of the encoder's width and these behind it;
// reader_engine.py says what they are.
enum { HEAD = 64, CODES = 8, MOST_WIDTH = 512 };
static int row_of(int width) { return (width + 2 * HEAD + 3 * CODES + 31) / 32 * 32; }
enum { WAITED, BEHIND, LANES };  // who goes first
enum { MOST_LOOKS = 2, MOST_HEAD = 65535, READERS_KEPT = 2, LOOK_EVERY_S = 5, FAILURES_ALLOWED = 2 };
static const double ENGINE_RESTS_MS = 4000, PROGRAM_RESTS_MS = 8000, BETWEEN_TURNS_MS = 100, NOBODY_CALLS_MS = 600000, EXAM_EVERY_MS = 10000, MOST_AWAKE_MS = 200;
static const float EXAM_ALLOWS = 0.02;  // a share may differ by this much from the one worked out by hand

static double tick;  // milliseconds in a tick of the clock
static double now(void) { return mach_absolute_time() * tick; }
static void rest(double ms) { mach_wait_until(mach_absolute_time() + ms / tick); }
static _Atomic double engine_ran, called;  // when a page was last read, and when somebody last asked for one
static BOOL nobody_calls(void) { return now() - atomic_load(&called) > NOBODY_CALLS_MS; }

// ---------------------------------------------------------------- a thread that is quick after a pause

typedef struct {
  os_workgroup_interval_t work;
  os_workgroup_join_token_s seat;
} Quick;

static void quick_join(Quick *q) {
  pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
  q->work = AudioWorkIntervalCreate("reader", OS_CLOCK_MACH_ABSOLUTE_TIME, NULL);
  if (q->work && os_workgroup_join(q->work, &q->seat)) q->work = NULL;
}
static void quick_leave(Quick *q) {
  if (q->work) os_workgroup_leave(q->work, &q->seat);
  q->work = NULL;
}
static void quick_start(Quick *q) {
  uint64_t t = mach_absolute_time();
  if (q->work && os_workgroup_interval_start(q->work, t, t + 1 / tick, NULL)) quick_leave(q);
}
static void quick_end(Quick *q) {
  if (q->work && os_workgroup_interval_finish(q->work, NULL)) quick_leave(q);
}

// ---------------------------------------------------------------- a chip that is awake while a request is answered

static _Atomic int answering;  // requests
static dispatch_semaphore_t first;

/// Keeps one core busy while requests are answered, for MOST_AWAKE_MS at most: by then the work itself keeps the chip awake.
static void *stay_awake(void *_) {
  Quick quick;
  quick_join(&quick);
  for (;;) {
    dispatch_semaphore_wait(first, DISPATCH_TIME_FOREVER);
    quick_start(&quick);
    for (double until = now() + MOST_AWAKE_MS; atomic_load(&answering) && now() < until;) __builtin_arm_yield();
    quick_end(&quick);
  }
  return NULL;
}
static void answer_begins(void) {
  if (!atomic_fetch_add(&answering, 1)) dispatch_semaphore_signal(first);
}
static void answer_ends(void) { atomic_fetch_sub(&answering, 1); }

// ---------------------------------------------------------------- one page at a time, those somebody waits for first

typedef struct {
  os_unfair_lock guard;
  BOOL taken;
  int waiting[LANES];
  dispatch_semaphore_t bell[LANES];
} Turn;

static void turn_make(Turn *t) {
  *t = (Turn){.guard = OS_UNFAIR_LOCK_INIT};
  for (int i = 0; i < LANES; i++) t->bell[i] = dispatch_semaphore_create(0);
}
static BOOL turn_try(Turn *t) {
  os_unfair_lock_lock(&t->guard);
  BOOL mine = !t->taken;
  t->taken = YES;
  os_unfair_lock_unlock(&t->guard);
  return mine;
}
static void turn_take(Turn *t, int lane) {
  os_unfair_lock_lock(&t->guard);
  BOOL mine = !t->taken;
  t->taken = YES;
  if (!mine) t->waiting[lane]++;
  os_unfair_lock_unlock(&t->guard);
  if (!mine) dispatch_semaphore_wait(t->bell[lane], DISPATCH_TIME_FOREVER);
}
/// Gives the turn to the next one that waits. It stays taken in between, so nobody can slip in.
static void turn_pass(Turn *t) {
  int lane = 0;
  os_unfair_lock_lock(&t->guard);
  while (lane < LANES && !t->waiting[lane]) lane++;
  if (lane < LANES) t->waiting[lane]--;
  else t->taken = NO;
  os_unfair_lock_unlock(&t->guard);
  if (lane < LANES) dispatch_semaphore_signal(t->bell[lane]);
}

// ---------------------------------------------------------------- one page length on the engine

static CVPixelBufferRef surface(size_t width, size_t height) {  // memory the engine reads and writes without a copy
  CVPixelBufferRef b = NULL;
  NSDictionary *how = @{(id)kCVPixelBufferIOSurfacePropertiesKey : @{}};
  CVPixelBufferCreate(NULL, width, height, kCVPixelFormatType_OneComponent16Half, (__bridge CFDictionaryRef)how, &b);
  return b;
}

@interface Engine : NSObject {
 @public
  int length;
  int used;             // rows the page before this one wrote
  _Atomic double ran;  // when it last read a page
  MLModel *model;
  id<MLFeatureProvider> input;
  MLPredictionOptions *into;
  CVPixelBufferRef page, read;
}
@end

@implementation Engine
- (instancetype)initFrom:(NSURL *)url length:(int)n width:(int)width error:(NSError **)e {
  self = [super init];
  MLModelConfiguration *how = [MLModelConfiguration new];
  how.computeUnits = MLComputeUnitsCPUAndNeuralEngine;
  model = [MLModel modelWithContentsOfURL:url configuration:how error:e];
  if (!model) return nil;
  length = used = n;
  int row = row_of(width);
  page = surface(row, n);
  read = surface(n, width);
  if (!page || !read) return nil;
  input = [[MLDictionaryFeatureProvider alloc] initWithDictionary:@{@"page" : [[MLMultiArray alloc] initWithPixelBuffer:page shape:@[ @1, @(n), @1, @(row) ]]} error:e];
  into = [MLPredictionOptions new];
  into.outputBackings = @{@"read" : [[MLMultiArray alloc] initWithPixelBuffer:read shape:@[ @1, @(width), @1, @(n) ]]};
  return input ? self : nil;
}
- (void)dealloc {
  CVPixelBufferRelease(page);
  CVPixelBufferRelease(read);
}
@end

// ---------------------------------------------------------------- small sums

static void gelu(float *x, int n) {
  for (int i = 0; i < n; i++) x[i] = 0.5f * x[i] * (1 + erff(x[i] * 0.70710678f));
}
static void shares(float *x, int n) {
  float top, sum;
  vDSP_maxv(x, 1, &top, n);
  top = -top;
  vDSP_vsadd(x, 1, &top, x, 1, n);
  vvexpf(x, x, &n);
  vDSP_sve(x, 1, &sum, n);
  vDSP_vsdiv(x, 1, &sum, x, 1, n);
}
/// out [rows] = gelu(weight [rows, columns] times x + bias)
static void layer(const float *weight, const float *bias, const float *x, int rows, int columns, float *out) {
  memcpy(out, bias, rows * sizeof(float));
  cblas_sgemv(CblasRowMajor, CblasNoTrans, rows, columns, 1, weight, columns, x, 1, 1, out, 1);
  gelu(out, rows);
}
static char *put(char *to, const float *x, uint32_t n) {
  memcpy(to, &n, 4);
  memcpy(to + 4, x, n * 4);
  return to + 4 + n * 4;
}

// ---------------------------------------------------------------- a trained reader

@interface Reader : NSObject {
 @public
  NSString *name;
  NSData *about, *tokenizer;
  NSArray<Engine *> *engines;  // the shortest first
  Turn turn;                   // one page at a time
  int failed;                  // pages in a row
  int width;                   // of the encoder
  int questions, most;         // most: the most answers a question has
  int looks;                   // how often each question looks at the text
  int *answers;                // how many a question has, 0 where they are marked in the text
  NSData *exam;                // exam.u32, nil when the reader has none
  int cases;
 @private
  const __fp16 *words;  // [VOCAB, width], the word vectors with their norm applied
  __fp16 *places;       // [MOST_TOKENS, 2 * HEAD], cosines and sines
  float *look, *answer, *lean, *marked, *pool, *pool_bias, *mark, *mark_bias;
  float *h, *seen, *found;  // working memory
}
@end

@implementation Reader

static float *floats(NSURL *folder, NSString *file) {
  NSData *d = [NSData dataWithContentsOfURL:[folder URLByAppendingPathComponent:[file stringByAppendingString:@".f32"]]];
  float *p = d ? malloc(d.length) : NULL;
  if (p) memcpy(p, d.bytes, d.length);
  return p;
}
static NSDictionary *json(NSData *d) { return d ? [NSJSONSerialization JSONObjectWithData:d options:0 error:nil] : nil; }
static NSData *file(NSURL *folder, NSString *n) { return [NSData dataWithContentsOfURL:[folder URLByAppendingPathComponent:n]]; }

- (BOOL)mapWords:(NSURL *)url {
  size_t bytes = (size_t)VOCAB * width * sizeof(__fp16);
  struct stat s;
  int fd = open(url.path.UTF8String, O_RDONLY);
  if (fd < 0) return NO;
  void *at = !fstat(fd, &s) && s.st_size == (off_t)bytes ? mmap(NULL, bytes, PROT_READ, MAP_PRIVATE, fd, 0) : MAP_FAILED;
  close(fd);
  if (at == MAP_FAILED) return NO;
  words = at;
  if (mlock(at, bytes)) perror("the word table may be paged out");
  return YES;
}

- (void)turn:(double)base {
  places = malloc(MOST_TOKENS * 2 * HEAD * sizeof(__fp16));
  for (int p = 0; p < MOST_TOKENS; p++)
    for (int i = 0; i < HEAD; i++) {
      double angle = p / pow(base, (i % (HEAD / 2)) * 2.0 / HEAD);
      places[(p * 2) * HEAD + i] = cos(angle);
      places[(p * 2 + 1) * HEAD + i] = sin(angle);
    }
}

- (instancetype)initFrom:(NSURL *)folder {
  self = [super init];
  turn_make(&turn);
  about = file(folder, @"reader.json");
  tokenizer = file(folder, @"tokenizer.json");
  exam = file(folder, @"exam.u32");
  NSDictionary *told = json(about), *shape = json(file(folder, @"answers.json"));
  width = [[shape[@"answers"] lastObject] intValue];
  if (!told || !shape || !tokenizer || width < HEAD || width > MOST_WIDTH || ![self mapWords:[folder URLByAppendingPathComponent:@"words.f16"]]) return nil;

  name = told[@"name"];
  NSArray *asked = told[@"questions"], *of_asks = shape[@"asks"];
  questions = (int)asked.count;
  most = [shape[@"answers"][1] intValue];
  looks = of_asks.count == 3 ? [of_asks[1] intValue] : 1;
  if (looks > MOST_LOOKS || [shape[@"pool.weight"][1] intValue] != (looks == 2 ? 6 : 3) * width) return nil;
  answers = calloc(questions, sizeof(int));
  for (int i = 0; i < questions; i++) answers[i] = [told[@"dynamic"] containsObject:asked[i]] ? 0 : (int)[told[@"answers"][asked[i]] count];

  float *weight = floats(folder, @"look.weight"), *asks = floats(folder, @"asks");
  answer = floats(folder, @"answers"), lean = floats(folder, @"lean"), marked = floats(folder, @"marked");
  pool = floats(folder, @"pool.weight"), pool_bias = floats(folder, @"pool.bias");
  mark = floats(folder, @"mark.weight"), mark_bias = floats(folder, @"mark.bias");
  BOOL whole = weight && asks && answer && lean && marked && pool && pool_bias && mark && mark_bias;
  if (whole) {  // what a question looks for, worked out once
    look = malloc(questions * looks * width * sizeof(float));
    cblas_sgemm(CblasRowMajor, CblasNoTrans, CblasNoTrans, questions * looks, width, width, 1 / sqrtf(width), asks, width, weight, width, 0, look, width);
  }
  free(weight), free(asks);
  if (!whole) return nil;
  [self turn:[told[@"turn"] doubleValue]];

  int rows = MOST_ASKS * looks + MOST_PARTS;
  h = malloc(width * MOST_TOKENS * sizeof(float));
  seen = malloc((size_t)rows * MOST_TOKENS * sizeof(float));
  found = malloc((size_t)rows * width * sizeof(float));
  NSMutableArray *all = [NSMutableArray new];
  for (NSNumber *n in [told[@"lengths"] sortedArrayUsingSelector:@selector(compare:)]) {
    NSError *e = nil;
    NSURL *program = [folder URLByAppendingPathComponent:[NSString stringWithFormat:@"read%@.mlmodelc", n]];
    Engine *g = [[Engine alloc] initFrom:program length:n.intValue width:width error:&e];
    if (!g) return printf("%s, %d tokens: %s\n", name.UTF8String, n.intValue, e.description.UTF8String), nil;
    [all addObject:g];
  }
  engines = all;
  for (Engine *g in engines)
    if (![self wake:g]) return nil;
  return engines.count ? self : nil;
}

- (void)dealloc {
  if (words) munmap((void *)words, (size_t)VOCAB * width * sizeof(__fp16));
  float *all[] = {look, answer, lean, marked, pool, pool_bias, mark, mark_bias, h, seen, found};
  for (size_t i = 0; i < sizeof all / sizeof *all; i++) free(all[i]);
  free(places), free(answers);
}

/// The text numbers of a token: its own, who may see it in the whole-text layers, and who in the near ones. Text 0 is the shared one.
static void number(__fp16 to[3 * CODES], int text) {
  for (int i = 0; i < CODES; i++) {
    to[i] = i == text ? 100 : 0;
    to[CODES + i] = text == 0 || i == text ? 0 : -1;
    to[2 * CODES + i] = i == text ? 0 : -1;
  }
}

- (void)write:(const Page *)p to:(Engine *)g starts:(int *)starts {
  CVPixelBufferLockBaseAddress(g->page, 0);
  char *base = CVPixelBufferGetBaseAddress(g->page);
  size_t step = CVPixelBufferGetBytesPerRow(g->page);
  int at = 0;
  for (int text = 0; text <= (int)p->parts; text++) {
    const uint32_t *ids = text ? p->part[text - 1].ids : p->shared;
    int n = text ? p->part[text - 1].tokens : p->tokens, first = text ? p->tokens : 0;  // each part's places go on from the shared text
    __fp16 numbers[3 * CODES];
    number(numbers, text);
    if (text) starts[text - 1] = at;
    for (int t = 0; t < n; t++, at++) {
      __fp16 *row = (__fp16 *)(base + at * step);
      memcpy(row, words + (size_t)ids[t] * width, width * sizeof(__fp16));
      memcpy(row + width, places + (size_t)(first + t) * 2 * HEAD, 2 * HEAD * sizeof(__fp16));
      memcpy(row + width + 2 * HEAD, numbers, sizeof numbers);
    }
  }
  for (int t = at; t < g->used; t++) {  // the rest is padding, which nobody sees
    __fp16 *row = (__fp16 *)(base + t * step);
    memset(row, 0, row_of(width) * sizeof(__fp16));
    for (int i = CODES; i < 3 * CODES; i++) row[width + 2 * HEAD + i] = -1;
  }
  g->used = at;
  CVPixelBufferUnlockBaseAddress(g->page, 0);
}

/// What was read, as h [width, n].
- (void)take:(int)n from:(Engine *)g {
  CVPixelBufferLockBaseAddress(g->read, kCVPixelBufferLock_ReadOnly);
  vImage_Buffer from = {CVPixelBufferGetBaseAddress(g->read), width, n, CVPixelBufferGetBytesPerRow(g->read)};
  vImage_Buffer to = {h, width, n, n * sizeof(float)};
  vImageConvert_Planar16FtoPlanarF(&from, &to, kvImageDoNotTile);
  CVPixelBufferUnlockBaseAddress(g->read, kCVPixelBufferLock_ReadOnly);
}

/// found: for each look of each question the mix of the tokens it looks at, from the shared text and its own part;
/// after those, for each part, the mean of its own tokens.
- (void)lookAt:(const Page *)p starts:(const int *)starts {
  int n = p->length, shared = p->tokens, rows = p->asked * looks, r = 0;
  for (uint32_t k = 0; k < p->parts; k++)
    for (uint32_t i = 0; i < p->part[k].asked; i++, r += looks) memcpy(found + r * width, look + p->part[k].asks[i] * looks * width, looks * width * sizeof(float));
  if (rows) cblas_sgemm(CblasRowMajor, CblasNoTrans, CblasNoTrans, rows, n, width, 1, found, width, h, n, 0, seen, n);
  memset(seen + (size_t)rows * n, 0, (size_t)p->parts * n * sizeof(float));
  r = 0;
  for (uint32_t k = 0; k < p->parts; k++) {
    int own = p->part[k].tokens;
    for (uint32_t i = 0; i < p->part[k].asked * looks; i++, r++) {
      float *row = seen + (size_t)r * n, both[MOST_TOKENS];
      memcpy(both, row, shared * sizeof(float));
      memcpy(both + shared, row + starts[k], own * sizeof(float));
      shares(both, shared + own);
      memset(row, 0, n * sizeof(float));
      memcpy(row, both, shared * sizeof(float));
      memcpy(row + starts[k], both + shared, own * sizeof(float));
    }
    float each = 1.f / own;
    vDSP_vfill(&each, seen + (size_t)(rows + k) * n + starts[k], 1, own);
  }
  cblas_sgemm(CblasRowMajor, CblasNoTrans, CblasTrans, rows + p->parts, width, n, 1, seen, n, h, n, 0, found, width);
}

/// The shares of one question's answers, written behind `to`. u: what its looks found.
- (char *)answer:(int)q of:(const Part *)t start:(int)start length:(int)n mean:(const float *)mean found:(const float *)u to:(char *)to {
  float x[6 * MOST_WIDTH], z[MOST_WIDTH], out[MOST_TOKENS];
  if (!answers[q]) {
    memcpy(x + width, u, width * sizeof(float));
    for (uint32_t m = 0; m < t->marked; m++) {
      cblas_scopy(width, h + start + t->marks[m], n, x, 1);
      layer(mark, mark_bias, x, width, 2 * width, z);
      out[m] = cblas_sdot(width, z, 1, marked + q * width, 1);
    }
    if (t->marked) shares(out, t->marked);
    return put(to, out, t->marked);
  }
  cblas_scopy(width, h + start, n, x, 1);
  memcpy(x + width, mean, width * sizeof(float));
  memcpy(x + 2 * width, u, looks * width * sizeof(float));
  if (looks == 2)  // and how the two looks differ
    for (int j = 0; j < width; j++) {
      x[4 * width + j] = fabsf(u[j] - u[width + j]);
      x[5 * width + j] = u[j] * u[width + j];
    }
  layer(pool, pool_bias, x, width, (looks == 2 ? 6 : 3) * width, z);
  memcpy(out, lean + q * most, answers[q] * sizeof(float));
  cblas_sgemv(CblasRowMajor, CblasNoTrans, answers[q], width, 1, answer + (size_t)q * most * width, width, z, 1, 1, out, 1);
  shares(out, answers[q]);
  return put(to, out, answers[q]);
}

/// One page through the engine, and the shares of its questions behind `to`. NULL when the engine gave nothing. Call it with the turn taken.
- (char *)read:(const Page *)p with:(Engine *)g to:(char *)to {
  int starts[MOST_PARTS], r = 0;
  [self write:p to:g starts:starts];
  id<MLFeatureProvider> read = [g->model predictionFromFeatures:g->input options:g->into error:nil];
  double t = now();
  atomic_store(&engine_ran, t);
  atomic_store(&g->ran, t);
  failed = read ? 0 : failed + 1;
  if (!read) return NULL;
  [self take:p->length from:g];
  [self lookAt:p starts:starts];
  for (uint32_t k = 0; k < p->parts; k++)
    for (uint32_t i = 0; i < p->part[k].asked; i++, r += looks)
      to = [self answer:p->part[k].asks[i] of:&p->part[k] start:starts[k] length:p->length mean:found + (p->asked * looks + k) * width found:found + r * width to:to];
  return to;
}

/// A small page with one question, to keep the engine and this program ready.
- (BOOL)wake:(Engine *)g {
  static const uint32_t ids[] = {100, 101, 102, 103}, none = 0;
  Page p = {.shared = ids, .length = 4, .parts = 1, .asked = 1, .part = {{.ids = ids, .tokens = 4, .marks = &none, .marked = 1, .asks = &none, .asked = 1}}};
  char *out = malloc(8 + 4 * MAX(most, 1));
  char *end = [self read:&p with:g to:out];
  free(out);
  return end != NULL;
}

- (Engine *)fits:(int)tokens {
  for (Engine *g in engines)
    if (g->length >= tokens) return g;
  return nil;
}
@end

// ---------------------------------------------------------------- the exam a reader brings with it

typedef struct {
  int status;
  const char *why;
} Outcome;
static Outcome answer_all(Reader *r, int lane, const uint32_t *words, size_t n, char **to);

/// Takes case k of the exam (reader_exam.py). Gives the milliseconds it took, below 0 when a share is wrong, and 0 when there is no such case.
static double take_case(Reader *r, int k) {
  Words w = {r->exam.bytes, r->exam.length / 4};
  for (;; k--) {
    const uint32_t *n = take(&w, 1), *asked = n ? take(&w, *n) : NULL, *m = asked ? take(&w, 1) : NULL, *right = m ? take(&w, *m) : NULL;
    if (!right) return 0;
    if (k) continue;
    static _Thread_local char got[1 << 16];
    char *end = got;
    double began = now();
    if (*m * 4 > sizeof got || answer_all(r, BEHIND, asked, *n, &end).status != 200 || end - got != *m * 4) return -1;
    double took = now() - began;
    for (uint32_t i = 0; i < *m;) {
      uint32_t many = right[i++];
      if (((uint32_t *)got)[i - 1] != many) return -1;
      for (; many; many--, i++)
        if (!(fabsf(((float *)got)[i] - ((const float *)right)[i]) <= EXAM_ALLOWS)) return -1;
    }
    return took;
  }
}
static BOOL passes(Reader *r) {
  double took = 1;
  int k = 0;
  while ((took = take_case(r, k)) > 0) k++;
  r->cases = k;
  if (took < 0) printf("%s gives a wrong share in case %d of its exam\n", r->name.UTF8String, k);
  return !took;
}

// ---------------------------------------------------------------- the readers that are loaded, the newest first

static os_unfair_lock shelf = OS_UNFAIR_LOCK_INIT;
static NSArray<Reader *> *readers;

static NSArray<Reader *> *loaded(void) {
  os_unfair_lock_lock(&shelf);
  NSArray *all = readers;
  os_unfair_lock_unlock(&shelf);
  return all;
}
static Reader *named(NSString *name) {
  for (Reader *r in loaded())
    if ([r->name isEqualToString:name]) return r;
  return nil;
}

static NSDate *made(NSURL *reader) {
  NSDictionary *is = [NSFileManager.defaultManager attributesOfItemAtPath:[reader URLByAppendingPathComponent:@"reader.json"].path error:nil];
  return is[NSFileModificationDate];
}

/// Loads what is new in the folder. To go back a step, touch the reader.json of the older reader. `refused` remembers what could not be loaded, so that it is tried and told once.
static void look_for_readers(NSURL *folder, NSMutableSet<NSString *> *refused) {
  NSMutableArray<NSURL *> *there = [NSMutableArray new];
  for (NSURL *u in [NSFileManager.defaultManager contentsOfDirectoryAtURL:folder includingPropertiesForKeys:nil options:NSDirectoryEnumerationSkipsHiddenFiles error:nil])
    if (made(u)) [there addObject:u];
  [there sortUsingComparator:^(NSURL *a, NSURL *b) { return [made(b) ?: NSDate.distantPast compare:made(a) ?: NSDate.distantPast]; }];
  NSMutableArray<Reader *> *next = [NSMutableArray new];
  for (NSURL *u in there) {
    if (next.count == READERS_KEPT) break;
    NSData *about = file(u, @"reader.json");
    Reader *r = named(json(about)[@"name"]);
    if (!r || ![r->about isEqual:about]) {
      NSString *key = [NSString stringWithFormat:@"%@ %@", u.path, made(u)];
      if ([refused containsObject:key]) continue;
      r = [[Reader alloc] initFrom:u];
      if (r && !passes(r)) r = [[Reader alloc] initFrom:u];  // once more, from the start
      if (r && !passes(r)) r = nil;
      printf("%s %s\n", u.lastPathComponent.UTF8String, r ? "is loaded" : "cannot be loaded");
      if (!r) [refused addObject:key];
      if (!r) continue;
    }
    [next addObject:r];
  }
  fflush(stdout);
  if (!next.count || [next isEqualToArray:loaded()]) return;
  os_unfair_lock_lock(&shelf);
  readers = next;
  os_unfair_lock_unlock(&shelf);
}

/// Gives each program of the newest reader its turn before it is let go. One page at a time, with a pause behind it, so
/// that a call never waits for more than one.
static void *keep_ready(void *_) {
  Quick quick;
  quick_join(&quick);
  double examined = now();
  int at = 0;
  for (;; rest(BETWEEN_TURNS_MS)) @autoreleasepool {
      if (nobody_calls()) continue;
      Reader *r = loaded().firstObject;
      if (r->cases && now() - examined > EXAM_EVERY_MS && now() - atomic_load(&called) > BETWEEN_TURNS_MS) {
        examined = now();
        int k = at++ % r->cases;
        if (take_case(r, k) < 0 && take_case(r, k) < 0) {
          printf("%s gives a wrong share in case %d of its exam, twice, so the server starts again\n", r->name.UTF8String, k);
          exit(1);
        }
      }
      Engine *next = r->engines.firstObject;
      for (Engine *g in r->engines)
        if (atomic_load(&g->ran) < atomic_load(&next->ran)) next = g;
      if (now() - atomic_load(&next->ran) < PROGRAM_RESTS_MS && now() - atomic_load(&engine_ran) < ENGINE_RESTS_MS) continue;
      if (!turn_try(&r->turn)) continue;
      quick_start(&quick);
      [r wake:next];
      quick_end(&quick);
      turn_pass(&r->turn);
    }
  return NULL;
}

// ---------------------------------------------------------------- a connection

/// Answers a request. The shares go behind *to, which moves on.
static Outcome answer_all(Reader *r, int lane, const uint32_t *words, size_t n, char **to) {
  if (!n) return (Outcome){400, "the request is cut off"};
  if (words[0] > MOST_PAGES) return (Outcome){400, "a number is out of range"};
  Words w = {words + 1, n - 1};
  size_t room = MOST_BYTES;
  for (uint32_t i = 0; i < words[0]; i++) {
    Page p;
    const char *wrong = next_page(&w, &p, r->answers, r->questions, &room);
    if (wrong) return (Outcome){400, wrong};
    if (!p.parts) continue;
    Engine *g = [r fits:p.length];
    if (!g) return (Outcome){413, "this reader has no page that long"};
    turn_take(&r->turn, lane);
    char *next = [r read:&p with:g to:*to];
    int failed = r->failed;
    turn_pass(&r->turn);
    if (failed > FAILURES_ALLOWED) {
      printf("the engine keeps failing, so the server starts again\n");
      exit(1);
    }
    if (!next) return (Outcome){500, "the engine failed"};
    *to = next;
  }
  return (Outcome){200, NULL};
}

/// The value of a header, NULL when it is not there. `head` ends with a line break before a 0.
static NSString *header(const char *head, const char *name) {
  size_t n = strlen(name);
  for (const char *line = strchr(head, '\n'); line; line = strchr(line + 1, '\n')) {
    if (strncasecmp(line + 1, name, n) || line[1 + n] != ':') continue;
    const char *from = line + 2 + n + strspn(line + 2 + n, " \t");
    return [[NSString alloc] initWithBytes:from length:strcspn(from, "\r\n") encoding:NSUTF8StringEncoding];
  }
  return nil;
}

static BOOL send_all(int line, const void *from, size_t n) {
  while (n) {
    ssize_t sent = send(line, from, n, 0);
    if (sent <= 0) return NO;
    from = (const char *)from + sent;
    n -= sent;
  }
  return YES;
}

/// One request, whose head ends in a 0. `out` has room for the reply's head and MOST_BYTES. NO when the line is broken.
static BOOL reply(int line, const char *head, const uint32_t *body, size_t bytes, char *out) {
  enum { ROOM = 512 };
  double began = now();
  Reader *newest = loaded().firstObject;
  NSData *whole = nil;
  char *shares = out + ROOM, *end = shares, spent[48] = "";
  Outcome o = {200, NULL};
  if (!strncmp(head, "POST /read ", 11)) {
    Reader *r = named(header(head, "x-reader"));
    atomic_store(&called, began);
    int lane = [header(head, "x-lane") isEqualToString:@"waited"] ? WAITED : BEHIND;
    o = r ? answer_all(r, lane, body, bytes / 4, &end) : (Outcome){409, "this reader is not loaded"};
    snprintf(spent, sizeof spent, "x-read-ms: %.2f\r\n", now() - began);
  } else if (!strncmp(head, "GET /reader ", 12)) whole = newest->about;
  else if (!strncmp(head, "GET /tokenizer ", 15)) whole = newest->tokenizer;
  else if (!strncmp(head, "GET /health ", 12)) end += snprintf(end, ROOM, "{\"status\":\"ok\"}");
  else o = (Outcome){404, "no such path"};
  if (o.why) end = shares + snprintf(shares, ROOM, "{\"error\":\"%s\"}", o.why);
  size_t n = whole ? whole.length : (size_t)(end - shares);
  char first[ROOM];
  int size = snprintf(first, sizeof first, "HTTP/1.1 %d %s\r\ncontent-type: %s\r\nx-newest: %s\r\n%scontent-length: %zu\r\n\r\n", o.status, o.why ? "No" : "OK",
                      spent[0] && !o.why ? "application/octet-stream" : "application/json", newest->name.UTF8String, spent, n);
  if (size < 0 || size >= ROOM) return NO;
  if (whole) return send_all(line, first, size) && send_all(line, whole.bytes, n);
  memcpy(shares - size, first, size);  // head and shares leave in one packet
  return send_all(line, shares - size, size + n);
}

static void *serve(void *given) {
  int line = (int)(intptr_t)given;
  size_t most = MOST_HEAD + MOST_BYTES, have = 0;
  char *in = malloc(most), *out = malloc(1024 + MOST_BYTES);
  uint32_t *body = malloc(MOST_BYTES);
  Quick quick;
  quick_join(&quick);
  for (BOOL open = YES; open;) {
    ssize_t n = recv(line, in + have, most - have, 0);
    if (n <= 0) break;
    have += n;
    quick_start(&quick);
    answer_begins();
    while (open && have) @autoreleasepool {
        char *stop = memmem(in, have, "\r\n\r\n", 4);
        if (!stop) {
          open = have < MOST_HEAD;
          break;
        }
        char kept = stop[2];
        stop[2] = 0;
        size_t bytes = strtoul(header(in, "content-length").UTF8String ?: "0", NULL, 10), all = stop + 4 - in + bytes;
        if (bytes > MOST_BYTES) open = NO;
        if (!open || have < all) {
          stop[2] = kept;
          break;
        }
        memcpy(body, stop + 4, bytes);
        open = reply(line, in, body, bytes, out);
        memmove(in, in + all, have -= all);
      }
    answer_ends();
    quick_end(&quick);
  }
  quick_leave(&quick);
  close(line);
  free(in), free(out), free(body);
  return NULL;
}

// ----------------------------------------------------------------

static BOOL start(void *(*run)(void *), void *with) {
  pthread_t t;
  pthread_attr_t how;
  pthread_attr_init(&how);
  pthread_attr_setstacksize(&how, 1 << 20);
  pthread_attr_setdetachstate(&how, PTHREAD_CREATE_DETACHED);
  int failed = pthread_create(&t, &how, run, with);
  pthread_attr_destroy(&how);
  return !failed;
}

int main(int count, char **given) {
  if (count != 4) return puts("reader-server <folder of readers> <address> <port>"), 2;
  mach_timebase_info_data_t base;
  mach_timebase_info(&base);
  tick = (double)base.numer / base.denom / 1e6;
  signal(SIGPIPE, SIG_IGN);
  first = dispatch_semaphore_create(0);

  struct sockaddr_in at = {.sin_family = AF_INET, .sin_port = htons(atoi(given[3])), .sin_addr.s_addr = inet_addr(given[2])};
  int door = socket(AF_INET, SOCK_STREAM, 0), yes = 1;
  setsockopt(door, SOL_SOCKET, SO_REUSEADDR, &yes, sizeof yes);
  if (bind(door, (struct sockaddr *)&at, sizeof at)) return perror("cannot take the address"), 1;

  NSURL *folder = [NSURL fileURLWithPath:@(given[1])];
  NSMutableSet *refused = [NSMutableSet new];
  look_for_readers(folder, refused);
  if (!loaded().count) return puts("no reader could be loaded"), 1;
  if (listen(door, 64)) return perror("cannot listen"), 1;
  printf("%s listens on %s:%s\n", loaded().firstObject->name.UTF8String, given[2], given[3]);
  fflush(stdout);

  dispatch_queue_t aside = dispatch_queue_create("readers", dispatch_queue_attr_make_with_qos_class(NULL, QOS_CLASS_UTILITY, 0));
  static dispatch_source_t each;  // static, or it is let go after its last use here and never fires
  each = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, aside);
  dispatch_source_set_timer(each, DISPATCH_TIME_NOW, LOOK_EVERY_S * NSEC_PER_SEC, NSEC_PER_SEC);
  dispatch_source_set_event_handler(each, ^{ look_for_readers(folder, refused); });
  dispatch_resume(each);
  atomic_store(&called, now());
  start(stay_awake, NULL);
  start(keep_ready, NULL);
  for (;;) {
    int line = accept(door, NULL, NULL);
    if (line < 0) continue;
    setsockopt(line, IPPROTO_TCP, TCP_NODELAY, &yes, sizeof yes);
    setsockopt(line, SOL_SOCKET, SO_KEEPALIVE, &yes, sizeof yes);
    if (!start(serve, (void *)(intptr_t)line)) close(line);
  }
}
