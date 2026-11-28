// indirect-calls — the equivalent-semantics C peer for the tuonelang
// `indirect-calls` workload (ADR-0008 Tier 1, the table shape of ADR-0033
// Stage A). Each of 2,000,000 iterations steps a linear congruential generator
// and calls one of eight dissimilar handlers held in an array of **function
// pointers**, the peer of tuonelang's fixed `[fn(take Int) -> Int; 8]`. The
// slot comes from the generator's state, so the compiler cannot know the target
// and cannot devirtualize the call or fold the loop. (The earlier workload
// passed one known `add`, and `-O2` folded `main` to `return 2000000`; issue
// #103.) The same handlers in the same order, the same seed, LCG and iteration
// count as the tuonelang program, all in 64-bit `long long`; `main` returns
// `acc % 256`, so the exit byte is 170.
//
// Checked by disassembly (gcc 15.2.0, x86-64, `cc -O2 -ffp-contract=off`,
// `objdump -d`): `dispatch` is inlined into `main`, and the call through the
// table is `call *%rcx` inside its loop.
static long long add_prime(long long x) { return (x + 7919) % 1000003; }
static long long times31(long long x) { return (x * 31) % 1000003; }
static long long xor_mask(long long x) { return (x ^ 370085) % 1000003; }
static long long square(long long x) { return (x * x) % 1000003; }
static long long shift_left(long long x) { return (x << 3) % 1000003; }
static long long shift_right(long long x) { return (x >> 2) + 12345; }
static long long mirror(long long x) { return 1000002 - x; }
static long long digits(long long x) { return ((x % 1000) * 997 + x / 1000) % 1000003; }

static long long dispatch(long long reps) {
    long long (*table[8])(long long) = {
        add_prime, times31, xor_mask, square, shift_left, shift_right, mirror, digits,
    };
    long long state = 42;
    long long acc = 0;
    for (long long i = 0; i < reps; i++) {
        state = (state * 1103515245 + 12345) % 2147483648;
        long long (*handler)(long long) = table[(state / 65536) % 8];
        acc = handler((acc + state) % 1000003);
    }
    return acc;
}

int main(void) {
    // acc stays in 0..1000003; the exit byte is acc % 256.
    return (int)(dispatch(2000000) % 256);
}
