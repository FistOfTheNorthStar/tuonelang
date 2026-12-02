/* match-dispatch — the equivalent-semantics C peer for the tuonelang
 * match-dispatch probe (ADR-0033's "Benchmark plan", committed for issue
 * #102). The same linear congruential generator, the same eight dissimilar
 * handlers and the same fold, 20,000,000 dispatches, through a C `switch` of
 * direct calls; the exit byte is the low byte of the fold, 169. */
#include <stdint.h>

static int64_t h0(int64_t x) { return x + 7; }
static int64_t h1(int64_t x) { return x * 3; }
static int64_t h2(int64_t x) { return x / 5; }
static int64_t h3(int64_t x) { return x ^ 21845; }
static int64_t h4(int64_t x) { return x * x % 1000003; }
static int64_t h5(int64_t x) { return x % 97 + 11; }
static int64_t h6(int64_t x) { return (x >> 3) + 1; }
static int64_t h7(int64_t x) { return 2147483647 - x; }

static int64_t dispatch(int64_t k, int64_t x) {
    switch (k) {
    case 0: return h0(x);
    case 1: return h1(x);
    case 2: return h2(x);
    case 3: return h3(x);
    case 4: return h4(x);
    case 5: return h5(x);
    case 6: return h6(x);
    case 7: return h7(x);
    default: return 0;
    }
}

int main(void) {
    int64_t x = 1, acc = 0;
    for (int64_t i = 0; i < 20000000; i++) {
        x = (x * 1103515245 + 12345) % 2147483648;
        acc = (acc + dispatch((x >> 16) % 8, x)) % 1000000007;
    }
    return (int)(acc % 256);
}
