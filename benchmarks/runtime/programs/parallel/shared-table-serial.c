// shared-table (serial baseline) — the equivalent-semantics C peer: the same
// four walks over the same table on one thread. Exit byte: 211.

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

int main(void) {
    long long *table = build_table();
    long long total = 0;
    for (long long w = 0; w < 4; w++) {
        total += walk(table, w);
    }
    free(table);
    return (int)(total & 0xff);
}
