// shared-refcount-atomic — the atomic-count C peer of the `shared-refcount`
// workload in ADR-0034's "Benchmark plan", committed as evidence for Q-0005
// (ADR-0034 D1: `Shared` is always atomically counted). It measures what a
// single-threaded clone/drop loop costs with D1's count protocol: a relaxed
// `fetch_add` to clone, an acquire-release `fetch_sub` to drop, the payload
// destroyed at zero. `shared-refcount-plain.c` is the same program with
// ordinary `size_t` counts, and the ratio of the two is the price of having
// no non-atomic sibling.
//
// One control block laid out as `abi.md` §Shared gives it ({ strong, weak,
// payload }) is shared by a root handle and a ring of 8 slots. Iteration i of
// N = 100,000,000 visits slot i % 8 and either drops the handle in it (a
// decrement) or clones the root into it (an increment), so the count climbs
// from 1 to 9 and falls back once every 16 iterations. Each iteration makes
// exactly one count update, never paired with its inverse in the same step,
// and the branch between the two is predictable, so mispredictions do not
// hide the cost of the count. The checksum folds the current strong count and
// the payload into `acc` every iteration. An empty `asm` with a "memory"
// clobber after each step makes the block's memory observable, so the count
// is loaded and stored once per iteration rather than kept in a register.
// `main` returns the top byte of `acc` (`acc >> 56`; the low byte of this
// fold is 0 for any odd multiplier at this N), so the exit byte is 49.
#include <stdatomic.h>
#include <stdint.h>
#include <stdlib.h>

#define N 100000000
#define SLOTS 8

struct block {
    _Atomic size_t strong;
    _Atomic size_t weak;
    int64_t payload;
};

static struct block *shared_new(int64_t payload) {
    struct block *b = malloc(sizeof *b);
    if (!b) abort();
    atomic_init(&b->strong, 1);
    atomic_init(&b->weak, 1);
    b->payload = payload;
    return b;
}

static struct block *shared_clone(struct block *b) {
    atomic_fetch_add_explicit(&b->strong, 1, memory_order_relaxed);
    return b;
}

static void shared_drop(struct block *b) {
    if (atomic_fetch_sub_explicit(&b->strong, 1, memory_order_acq_rel) == 1) {
        if (atomic_fetch_sub_explicit(&b->weak, 1, memory_order_acq_rel) == 1) free(b);
    }
}

static size_t strong_count(struct block *b) {
    return atomic_load_explicit(&b->strong, memory_order_relaxed);
}

int main(void) {
    struct block *root = shared_new(1000003);
    struct block *ring[SLOTS] = {0};
    uint64_t acc = 0;
    for (int64_t i = 0; i < N; i++) {
        size_t slot = (size_t)(i % SLOTS);
        if (ring[slot]) {
            shared_drop(ring[slot]);
            ring[slot] = 0;
        } else {
            ring[slot] = shared_clone(root);
        }
        __asm__ volatile("" : : "r"(root), "r"(ring) : "memory");
        acc = acc * 31 + strong_count(root) * (uint64_t)root->payload;
    }
    for (size_t s = 0; s < SLOTS; s++) {
        if (ring[s]) shared_drop(ring[s]);
    }
    shared_drop(root);
    return (int)(acc >> 56);
}
