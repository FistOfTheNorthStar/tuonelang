//! The memory allocation boundary.
//!
//! Every heap allocation a tuonelang program makes — for `Box`, `Shared`,
//! `String`, and `Array` — passes through two C-ABI runtime symbols, so the
//! allocator is a single seam with one definition. See
//! [`specification/abi.md`](../../../specification/abi.md).
//!
//! ```text
//! void *tuo_rt_alloc(size_t size, size_t align);            // never null; traps on OOM
//! void  tuo_rt_dealloc(void *ptr, size_t size, size_t align);
//! ```
//!
//! The size/align are always the *layout* values from [`crate::abi`]. Carrying
//! them back into `dealloc` keeps the runtime free of allocation metadata, and
//! since ADR-0055 the allocator relies on them: the size chooses the free list
//! a small block returns to, so it must be the one the block was allocated
//! with (`tuo-cli/tests/alloc_sizes.rs` holds both backends to that).
//!
//! The **operative allocator is C** ([`alloc_runtime_c_source`]) — the build
//! driver links it into every built binary so a generated executable needs no
//! Rust runtime, and because this crate forbids `unsafe`, a real aligned heap
//! allocator cannot live here anyway. What *does* live here in Rust is the
//! allocator's **policy**, the part that is pure and testable independent of
//! any real allocation: the zero-size sentinel, the minimum alignment, which
//! requests the small-block pool serves and at what size, and the
//! decision to trap (never return null) on failure. The Rust policy and the C
//! source are pinned to agree by this module's tests, so the boundary's
//! observable contract is fixed without invoking a C compiler.

use crate::TrapCode;

/// The name of the C-ABI symbol generated code calls to allocate.
pub const ALLOC_SYMBOL: &str = "tuo_rt_alloc";

/// The name of the C-ABI symbol generated code calls to free.
pub const DEALLOC_SYMBOL: &str = "tuo_rt_dealloc";

/// The non-null pointer value returned for a zero-size allocation.
///
/// A zero-size request must still return a non-null pointer that is never
/// dereferenced and is handed back to `dealloc` unchanged. The value is a fixed
/// sentinel equal to the largest alignment v0 requests (a pointer-word times
/// eight), so it satisfies any `align` a zero-size layout could carry.
pub const ZERO_SIZE_SENTINEL: usize = 64;

/// An alignment plain `malloc` guarantees on every supported host: a request
/// aligned to at most this takes `malloc`, a stricter one `aligned_alloc`.
///
/// It is the pointer word, the smallest `_Alignof(max_align_t)` among the
/// hosts (Apple's arm64 ABI makes `long double` a `double`, so it is 8 there
/// and 16 elsewhere), and every v0 layout is at most word-aligned. The C
/// source asserts the host agrees with it at compile time.
pub const MALLOC_ALIGN: usize = 8;

/// The largest request, in bytes, the small-block pool serves (ADR-0055).
/// Larger ones go to `malloc`.
pub const SMALL_MAX: usize = 256;

/// The spacing of the pool's size classes, and so every pooled block's
/// alignment. A free block holds two pointers, which is the lower limit.
pub const SMALL_GRANULE: usize = 16;

/// The most blocks of one class that move between a thread and the shared
/// pool together.
pub const SMALL_BATCH_MAX: usize = 128;

/// The most bytes in one such batch, so large classes move fewer blocks.
pub const SMALL_BATCH_BYTES: usize = 8192;

/// How much memory the pool takes from `malloc` at a time.
pub const SMALL_CHUNK_BYTES: usize = 65536;

/// The C-ABI symbol a finishing runtime thread calls to return its cached
/// blocks to the shared pool.
pub const ALLOC_THREAD_EXIT_SYMBOL: &str = "tuo_rt_alloc_thread_exit";

/// The fewest bytes a growing `String`/`Array` buffer is given: one cache
/// line. See [`min_growth_capacity`].
pub const MIN_GROWTH_BYTES: u64 = 64;

/// The smallest capacity, in elements of `stride` bytes, a buffer grows to.
///
/// Growth is `max(needed, cap × 2, min_growth_capacity(stride))`. Doubling
/// from 1 spends its first several reallocations — each an allocate, copy, and
/// free — on buffers of one, two, and four elements; starting at a cache line
/// (8 `Int`s, 64 bytes of a `String`, one element of 64 bytes or more) skips
/// them for at most 64 bytes of slack. Capacity is unobservable (the
/// interpreter and native builds agree on length and contents, never on
/// capacity), so this is a free choice, made once here so both backends make
/// it identically.
#[must_use]
pub const fn min_growth_capacity(stride: u64) -> u64 {
    if stride == 0 || stride >= MIN_GROWTH_BYTES {
        1
    } else {
        MIN_GROWTH_BYTES / stride
    }
}

/// The trap code the allocator raises when it cannot satisfy a request.
///
/// Out-of-memory is a deterministic abort, not a value a program can observe;
/// the closest stable [`TrapCode`] for "the requested size is unsatisfiable" is
/// [`TrapCode::IntegerOverflow`] (an allocation that overflows the address
/// space is the same failure class). Both the Rust policy and the C source use
/// this exact code so a native OOM aborts identically to the reference.
pub const ALLOC_FAILURE_TRAP: TrapCode = TrapCode::IntegerOverflow;

/// What `tuo_rt_alloc` does with a request, before touching any real memory —
/// the pure policy the C allocator implements.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AllocDecision {
    /// A zero-size request: return the [`ZERO_SIZE_SENTINEL`] without
    /// allocating. `align` never matters — the sentinel satisfies every v0
    /// alignment.
    Sentinel,
    /// Serve a small request from the pool, as a block of this size class.
    Pool {
        /// The class's block size: the request rounded up to [`SMALL_GRANULE`].
        bytes: usize,
    },
    /// A real allocation of `bytes` at `align`, where `align` has been raised
    /// to at least a pointer word and `bytes` rounded up to a multiple of
    /// `align` (the shape C's `aligned_alloc` requires). If the underlying
    /// allocator returns null, the runtime raises [`ALLOC_FAILURE_TRAP`].
    Allocate {
        /// The allocation size, rounded up to a multiple of `align`.
        bytes: usize,
        /// The alignment, at least a pointer word, a power of two.
        align: usize,
    },
}

/// The pure allocation policy: given a layout's `size`/`align`, decide what the
/// allocator does. This is exactly the branch structure of `tuo_rt_alloc` in
/// [`alloc_runtime_c_source`], factored out so it is testable without a real
/// heap.
#[must_use]
pub fn alloc_decision(size: usize, align: usize) -> AllocDecision {
    if size == 0 {
        return AllocDecision::Sentinel;
    }
    if size <= SMALL_MAX && align <= MALLOC_ALIGN {
        return AllocDecision::Pool {
            bytes: size.next_multiple_of(SMALL_GRANULE),
        };
    }
    let align = align.max(size_of::<usize>());
    // Round `size` up to a multiple of `align`, saturating so an overflowing
    // request degrades to the max — which the C allocator will fail and trap on
    // rather than wrapping to a small allocation.
    let bytes = size
        .checked_add(align - 1)
        .map_or(usize::MAX, |sum| sum & !(align - 1));
    AllocDecision::Allocate { bytes, align }
}

/// The C source of the runtime's allocation boundary.
///
/// The build driver writes this to a `.c` file, compiles it, and links it into
/// the final executable so [`ALLOC_SYMBOL`]/[`DEALLOC_SYMBOL`] resolve. It is
/// C over the standard headers and POSIX threads, so it compiles anywhere the
/// platform `cc` runs and drags no Rust runtime into the target binary.
///
/// Behavior mirrors [`alloc_decision`] and
/// [`specification/abi.md`](../../../specification/abi.md):
///
/// - `tuo_rt_alloc(size, align)` returns an `align`-aligned block of at least
///   `size` bytes, never null; a zero `size` returns the
///   [`ZERO_SIZE_SENTINEL`]; a failed allocation calls `tuo_rt_trap` with
///   [`ALLOC_FAILURE_TRAP`] and never returns.
/// - `tuo_rt_dealloc(ptr, size, align)` releases a block; a zero-size block
///   (the sentinel) is a no-op. **`size` and `align` must be the ones the
///   block was allocated with**: they choose the free list it returns to, so
///   a wrong size corrupts the heap.
/// - `tuo_rt_alloc_thread_exit()` hands a finished thread's cached blocks to
///   the shared pool. Every runtime thread calls it last.
///
/// # The small-block pool (ADR-0055)
///
/// A block of at most [`SMALL_MAX`] bytes is served from a per-thread free
/// list for its 16-byte size class: a pop to allocate, a push to free, no lock
/// and no header. A thread holds at most two batches of a class. When a free
/// fills the second, the older one moves to a shared pool under a lock, and an
/// empty thread takes a whole batch back, so blocks allocated on one thread
/// and freed on another (every heap-owning `par_map` result) are reused rather
/// than piling up. Anything larger goes to `malloc`.
#[must_use]
pub fn alloc_runtime_c_source() -> String {
    // `aligned_alloc` (C11) requires `size` be a multiple of `align`; the
    // rounding here matches `alloc_decision`. An alignment `malloc` already
    // guarantees (`MALLOC_ALIGN` — and every v0 layout is at most
    // word-aligned) takes plain `malloc`: `aligned_alloc` goes through the
    // slower memalign route even when the request needs nothing `malloc`
    // lacks. `tuo_rt_trap` is declared by `trap_runtime_c_source`; both C
    // units link together, so the extern resolves against it.
    format!(
        r#"#include <pthread.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

extern void tuo_rt_trap(int code);

_Static_assert(_Alignof(max_align_t) >= {malloc_align}, "malloc must guarantee MALLOC_ALIGN");

/* A free block. `next` links a list; `batch`, used only in a list's first */
/* block while the list is in the shared pool, links the pool's lists.     */
typedef struct tuo_rt_block {{
    struct tuo_rt_block *next;
    struct tuo_rt_block *batch;
}} tuo_rt_block;

_Static_assert(sizeof(tuo_rt_block) <= {granule}, "a free block must fit the smallest class");

/* One thread's cache of one class: the list in use, how many frees it may */
/* still take, and at most one full batch in reserve.                      */
typedef struct {{
    tuo_rt_block *head;
    tuo_rt_block *spare;
    long room;
}} tuo_rt_cache;

#define TUO_CLASSES ({small_max} / {granule} + 1)

static _Thread_local tuo_rt_cache tuo_rt_caches[TUO_CLASSES];

static pthread_mutex_t tuo_rt_pool_lock = PTHREAD_MUTEX_INITIALIZER;
static tuo_rt_block *tuo_rt_pool[TUO_CLASSES];
static char *tuo_rt_chunk;
static size_t tuo_rt_chunk_left;

/* Blocks per batch: up to {batch_max}, but no more than {batch_bytes} bytes. */
static long tuo_rt_batch(size_t class) {{
    size_t n = {batch_bytes} / (class * {granule});
    return n < {batch_max} ? (long)n : {batch_max};
}}

/* Give the pool a list. The caller holds the lock. */
static void tuo_rt_pool_put(size_t class, tuo_rt_block *list) {{
    if (list == NULL) return;
    list->batch = tuo_rt_pool[class];
    tuo_rt_pool[class] = list;
}}

/* The list in use is empty: take the spare, else a batch from the pool,   */
/* else carve one from the current chunk. A list may be shorter than a     */
/* batch, so `room` is set as if it were full: too little room only means  */
/* handing a short list on early.                                          */
static __attribute__((noinline)) void *tuo_rt_refill(size_t class) {{
    tuo_rt_cache *cache = &tuo_rt_caches[class];
    tuo_rt_block *list = cache->spare;
    if (list != NULL) {{
        cache->spare = NULL;
    }} else {{
        size_t size = class * {granule};
        char *fresh = NULL;
        size_t count = 0;
        pthread_mutex_lock(&tuo_rt_pool_lock);
        list = tuo_rt_pool[class];
        if (list != NULL) {{
            tuo_rt_pool[class] = list->batch;
        }} else {{
            if (tuo_rt_chunk_left < size) {{
                char *chunk = malloc({chunk_bytes});
                if (chunk == NULL) {{
                    pthread_mutex_unlock(&tuo_rt_pool_lock);
                    tuo_rt_trap({failure});
                    abort();
                }}
                tuo_rt_chunk = chunk;
                tuo_rt_chunk_left = {chunk_bytes};
            }}
            count = tuo_rt_chunk_left / size;
            if (count > (size_t)tuo_rt_batch(class)) count = (size_t)tuo_rt_batch(class);
            fresh = tuo_rt_chunk;
            tuo_rt_chunk += count * size;
            tuo_rt_chunk_left -= count * size;
        }}
        pthread_mutex_unlock(&tuo_rt_pool_lock);
        while (count > 0) {{
            tuo_rt_block *block = (tuo_rt_block *)(void *)(fresh + --count * size);
            block->next = list;
            list = block;
        }}
    }}
    cache->head = list->next;
    cache->room = 1;
    return list;
}}

/* The list in use is full: keep it as the spare, passing on the old one.  */
static __attribute__((noinline)) void tuo_rt_retire(size_t class) {{
    tuo_rt_cache *cache = &tuo_rt_caches[class];
    if (cache->spare != NULL) {{
        pthread_mutex_lock(&tuo_rt_pool_lock);
        tuo_rt_pool_put(class, cache->spare);
        pthread_mutex_unlock(&tuo_rt_pool_lock);
    }}
    cache->spare = cache->head;
    cache->head = NULL;
    cache->room = tuo_rt_batch(class);
}}

void *tuo_rt_alloc(size_t size, size_t align) {{
    if (size - 1 < {small_max} && align <= {malloc_align}) {{
        size_t class = (size + ({granule} - 1)) / {granule};
        tuo_rt_cache *cache = &tuo_rt_caches[class];
        tuo_rt_block *block = cache->head;
        if (block == NULL) return tuo_rt_refill(class);
        cache->head = block->next;
        cache->room++;
        return block;
    }}
    if (size == 0) return (void *){sentinel};
    if (align < sizeof(void *)) align = sizeof(void *);
    size_t rounded = (size + (align - 1)) & ~(align - 1);
    void *p = align <= {malloc_align} ? malloc(rounded)
                                 : aligned_alloc(align, rounded);
    if (p == NULL) tuo_rt_trap({failure});
    return p;
}}

void tuo_rt_dealloc(void *ptr, size_t size, size_t align) {{
    if (ptr == NULL || ptr == (void *){sentinel}) return;
    if (size - 1 < {small_max} && align <= {malloc_align}) {{
        size_t class = (size + ({granule} - 1)) / {granule};
        tuo_rt_cache *cache = &tuo_rt_caches[class];
        tuo_rt_block *block = ptr;
        block->next = cache->head;
        cache->head = block;
        if (cache->room-- <= 1) tuo_rt_retire(class);
        return;
    }}
    free(ptr);
}}

void tuo_rt_alloc_thread_exit(void) {{
    pthread_mutex_lock(&tuo_rt_pool_lock);
    for (size_t class = 1; class < TUO_CLASSES; class++) {{
        tuo_rt_cache *cache = &tuo_rt_caches[class];
        tuo_rt_pool_put(class, cache->head);
        tuo_rt_pool_put(class, cache->spare);
        cache->head = NULL;
        cache->spare = NULL;
        cache->room = 0;
    }}
    pthread_mutex_unlock(&tuo_rt_pool_lock);
}}
"#,
        sentinel = ZERO_SIZE_SENTINEL,
        failure = ALLOC_FAILURE_TRAP.as_i32(),
        malloc_align = MALLOC_ALIGN,
        granule = SMALL_GRANULE,
        small_max = SMALL_MAX,
        batch_max = SMALL_BATCH_MAX,
        batch_bytes = SMALL_BATCH_BYTES,
        chunk_bytes = SMALL_CHUNK_BYTES,
    )
}

#[cfg(test)]
mod tests {
    use super::{
        ALLOC_FAILURE_TRAP, ALLOC_SYMBOL, ALLOC_THREAD_EXIT_SYMBOL, AllocDecision, DEALLOC_SYMBOL,
        MALLOC_ALIGN, SMALL_BATCH_BYTES, SMALL_CHUNK_BYTES, SMALL_GRANULE, SMALL_MAX,
        ZERO_SIZE_SENTINEL, alloc_decision, alloc_runtime_c_source, min_growth_capacity,
    };

    #[test]
    fn a_zero_size_request_returns_the_sentinel() {
        assert_eq!(alloc_decision(0, 8), AllocDecision::Sentinel);
        assert_eq!(alloc_decision(0, 1), AllocDecision::Sentinel);
        assert_eq!(ZERO_SIZE_SENTINEL % 8, 0, "the sentinel is 8-aligned");
    }

    #[test]
    fn a_real_request_rounds_size_up_and_raises_small_alignments() {
        // align raised to a pointer word (8), size rounded up to a multiple of it.
        assert_eq!(
            alloc_decision(SMALL_MAX + 1, 1),
            AllocDecision::Allocate {
                bytes: SMALL_MAX + 8,
                align: 8
            }
        );
        // A larger alignment is honored as-is.
        assert_eq!(
            alloc_decision(1, 16),
            AllocDecision::Allocate {
                bytes: 16,
                align: 16
            }
        );
    }

    #[test]
    fn a_small_request_is_pooled_at_its_size_class() {
        let pooled = |bytes| AllocDecision::Pool { bytes };
        assert_eq!(alloc_decision(1, 1), pooled(16));
        assert_eq!(alloc_decision(16, 8), pooled(16));
        assert_eq!(alloc_decision(17, 8), pooled(32));
        assert_eq!(alloc_decision(SMALL_MAX, 8), pooled(SMALL_MAX));
        // A pooled block promises only `MALLOC_ALIGN`.
        assert!(matches!(
            alloc_decision(16, 16),
            AllocDecision::Allocate { .. }
        ));
        // What the C indexes and divides by must come out whole.
        assert_eq!(SMALL_MAX % SMALL_GRANULE, 0);
        const { assert!(SMALL_BATCH_BYTES >= SMALL_MAX && SMALL_CHUNK_BYTES >= SMALL_BATCH_BYTES) };
    }

    #[test]
    fn growth_starts_at_one_cache_line_of_elements() {
        assert_eq!(min_growth_capacity(1), 64); // a String's bytes
        assert_eq!(min_growth_capacity(8), 8); // Int
        assert_eq!(min_growth_capacity(16), 4); // Str
        assert_eq!(min_growth_capacity(24), 2);
        assert_eq!(min_growth_capacity(64), 1);
        assert_eq!(min_growth_capacity(200), 1);
        assert_eq!(min_growth_capacity(0), 1); // a zero-sized element
    }

    #[test]
    fn the_c_source_defines_both_boundary_symbols_and_matches_the_policy() {
        let source = alloc_runtime_c_source();
        assert!(source.contains(&format!("void *{ALLOC_SYMBOL}(")));
        assert!(source.contains(&format!("void {DEALLOC_SYMBOL}(")));
        assert!(source.contains(&format!("void {ALLOC_THREAD_EXIT_SYMBOL}(void)")));
        // Both directions make the same choice of pool or `malloc`.
        let pooled = format!("if (size - 1 < {SMALL_MAX} && align <= {MALLOC_ALIGN})");
        assert_eq!(source.matches(&pooled).count(), 2);
        // OOM routes to the trap with the policy's code; never returns null.
        assert!(source.contains(&format!("tuo_rt_trap({});", ALLOC_FAILURE_TRAP.as_i32())));
        assert!(source.contains("aligned_alloc(align, rounded)"));
        // Alignments `malloc` already guarantees take its fast path.
        assert!(source.contains(&format!("align <= {MALLOC_ALIGN} ? malloc(rounded)")));
        assert!(source.contains(&format!("_Alignof(max_align_t) >= {MALLOC_ALIGN}")));
        // The zero-size sentinel value matches the Rust policy.
        assert!(source.contains(&format!("return (void *){ZERO_SIZE_SENTINEL};")));
        assert!(source.contains(&format!("ptr == (void *){ZERO_SIZE_SENTINEL}")));
    }
}
