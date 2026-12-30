// shared-table (parallel) — the equivalent-semantics C peer: the same four
// walks on four POSIX threads, all reading one `const` table, mirroring
// `std::rt::par_map_with`'s structured fork-join. Exit byte: 211.

#include <pthread.h>
#include <stdlib.h>

#define TABLE_SIZE 65536
#define STEPS 2000000

static long long *build_table(void) {
    long long *table = malloc(TABLE_SIZE * sizeof *table);
    if (!table) abort();
    long long x = 1;
    for (long long i = 0; i < TABLE_SIZE; i++) {
        x = (x * 69069 + 12345) % 4294967296LL;
        table[i] = x / 65536;
    }
    return table;
}

static long long walk(const long long *table, long long w) {
    long long slot = w * 9973;
    long long total = 0;
    for (long long k = 0; k < STEPS; k++) {
        long long value = table[slot];
        total = (total + value) % 1048576;
        slot = (value + k) % TABLE_SIZE;
    }
    return total;
}

typedef struct {
    const long long *table;
    long long walk;
    long long result;
} walk_ctx;

static void *walk_worker(void *arg) {
    walk_ctx *ctx = (walk_ctx *)arg;
    ctx->result = walk(ctx->table, ctx->walk);
    return 0;
}

int main(void) {
    long long *table = build_table();
    pthread_t threads[4];
    walk_ctx ctx[4];
    for (long long w = 0; w < 4; w++) {
        ctx[w].table = table;
        ctx[w].walk = w;
        ctx[w].result = 0;
        pthread_create(&threads[w], 0, walk_worker, &ctx[w]);
    }
    long long total = 0;
    for (long long w = 0; w < 4; w++) {
        pthread_join(threads[w], 0);
        total += ctx[w].result;
    }
    free(table);
    return (int)(total & 0xff);
}
