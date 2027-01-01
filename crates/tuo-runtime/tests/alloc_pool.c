/* The allocator shim's checker, driven by tests/alloc_pool.rs.
 *
 * The shim is compiled with `malloc` and `free` renamed to the counting pair
 * below, so this file sees exactly what the pool takes from the system. */
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern void *tuo_rt_alloc(size_t size, size_t align);
extern void tuo_rt_dealloc(void *ptr, size_t size, size_t align);
extern void tuo_rt_alloc_thread_exit(void);

static _Atomic long taken;    /* calls the shim made to malloc */
static _Atomic long returned; /* calls the shim made to free   */

void *test_malloc(size_t size) {
    taken++;
    return malloc(size);
}

void test_free(void *ptr) {
    returned++;
    free(ptr);
}

void tuo_rt_trap(int code) {
    fprintf(stderr, "trap %d\n", code);
    exit(1);
}

#define CHECK(cond, ...)                                    \
    do {                                                    \
        if (!(cond)) {                                      \
            fprintf(stderr, "line %d: ", __LINE__);         \
            fprintf(stderr, __VA_ARGS__);                   \
            fprintf(stderr, "\n");                          \
            exit(1);                                        \
        }                                                   \
    } while (0)

static uint64_t next(uint64_t *state) {
    uint64_t x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    return *state = x;
}

typedef struct {
    unsigned char *ptr;
    size_t size;
    unsigned char tag;
} held;

static void fill(held *h) { memset(h->ptr, h->tag, h->size); }

static void verify(const held *h) {
    for (size_t i = 0; i < h->size; i++)
        CHECK(h->ptr[i] == h->tag, "a live %zu-byte block changed at %zu", h->size, i);
}

/* Every live block keeps its bytes while others come and go: an overlap, a
 * block handed out twice, or a free-list write into a live block shows. */
#define LIVE 1500
static void churn(uint64_t seed, long steps) {
    held *live = calloc(LIVE, sizeof *live);
    CHECK(live != NULL, "no memory");
    for (long step = 0; step < steps; step++) {
        held *h = &live[next(&seed) % LIVE];
        if (h->ptr != NULL) {
            verify(h);
            tuo_rt_dealloc(h->ptr, h->size, 8);
            h->ptr = NULL;
        } else {
            h->size = 1 + next(&seed) % (next(&seed) % 8 == 0 ? 2000 : 300);
            h->tag = (unsigned char)next(&seed);
            h->ptr = tuo_rt_alloc(h->size, 8);
            CHECK(((uintptr_t)h->ptr & 7) == 0, "a %zu-byte block is misaligned", h->size);
            fill(h);
        }
    }
    for (long i = 0; i < LIVE; i++) {
        if (live[i].ptr == NULL) continue;
        verify(&live[i]);
        tuo_rt_dealloc(live[i].ptr, live[i].size, 8);
    }
    free(live);
}

static void *churn_thread(void *arg) {
    churn((uint64_t)(uintptr_t)arg, 60000);
    tuo_rt_alloc_thread_exit();
    return 0;
}

/* One par_map round whose results own heap memory: workers allocate, the main
 * thread checks and frees. */
#define WORKERS 4
#define RESULTS 1000
static held results[WORKERS][RESULTS];

static void *produce(void *arg) {
    held *out = arg;
    for (long i = 0; i < RESULTS; i++) {
        out[i].size = 1 + (size_t)(i * 7 % 256);
        out[i].tag = (unsigned char)i;
        out[i].ptr = tuo_rt_alloc(out[i].size, 1);
        fill(&out[i]);
    }
    tuo_rt_alloc_thread_exit();
    return 0;
}

static void fork_join(void *(*body)(void *), int produces) {
    pthread_t threads[WORKERS];
    for (long w = 0; w < WORKERS; w++) {
        void *arg = produces ? (void *)results[w] : (void *)(uintptr_t)(w + 1);
        CHECK(pthread_create(&threads[w], 0, body, arg) == 0, "no thread");
    }
    for (long w = 0; w < WORKERS; w++) pthread_join(threads[w], 0);
}

static void produce_and_free(void) {
    fork_join(produce, 1);
    for (long w = 0; w < WORKERS; w++)
        for (long i = 0; i < RESULTS; i++) {
            verify(&results[w][i]);
            tuo_rt_dealloc(results[w][i].ptr, results[w][i].size, 1);
        }
}

int main(void) {
    /* The empty and the oversized request. */
    void *empty = tuo_rt_alloc(0, 8);
    CHECK(empty == (void *)TUO_SENTINEL, "a zero-size request is the sentinel");
    tuo_rt_dealloc(empty, 0, 8);
    tuo_rt_dealloc(0, 8, 8);
    CHECK(taken == 0 && returned == 0, "neither reaches malloc");
    void *big = tuo_rt_alloc(TUO_SMALL_MAX + 1, 8);
    CHECK(taken == 1, "a large block comes from malloc");
    tuo_rt_dealloc(big, TUO_SMALL_MAX + 1, 8);
    CHECK(returned == 1, "and goes back to free");

    /* An alignment the pool does not promise is still honored. */
    void *aligned = tuo_rt_alloc(48, 64);
    CHECK(((uintptr_t)aligned & 63) == 0, "a stricter alignment is honored");
    tuo_rt_dealloc(aligned, 48, 64);

    churn(0x9e3779b97f4a7c15ULL, 400000);
    fork_join(churn_thread, 0);

    /* Memory is reused, not merely freed: after a few rounds have sized the
     * pool, hundreds more take nothing from malloc. Without the batch limit
     * the main thread hoards every result; without the thread-exit call each
     * finished worker strands its cache. Either grows without bound. */
    for (int round = 0; round < 40; round++) produce_and_free();
    long settled = taken;
    for (int round = 0; round < 400; round++) produce_and_free();
    long grown = taken - settled;
    CHECK(grown <= 8, "the pool grew by %ld chunks over 400 identical rounds", grown);

    puts("ok");
    return 0;
}
