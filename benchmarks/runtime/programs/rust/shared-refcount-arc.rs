//! shared-refcount-arc — the `Arc` Rust peer of the `shared-refcount` workload
//! in ADR-0034's "Benchmark plan", committed as evidence for Q-0005 (ADR-0034
//! D1: `Shared` is always atomically counted). `Rc` and `Arc` are the closest
//! public measurement of what a non-atomic sibling would save: this file and
//! `shared-refcount-rc.rs` differ only in which one they use.
//!
//! The program is `../c/shared-refcount-atomic.c` in Rust: one `Arc<i64>`
//! holding 1,000,003 is shared by a root handle and a ring of 8 slots.
//! Iteration i of N = 100,000,000 visits slot i % 8 and either drops the
//! handle in it or clones the root into it, so the count climbs from 1 to 9
//! and falls back once every 16 iterations, and the branch between the two is
//! predictable. The checksum folds the current strong count and the payload
//! into `acc` every iteration, and `std::hint::black_box` on the handles after
//! each step keeps the count in memory, updated once per iteration. Exit byte:
//! the top byte of `acc` (`acc >> 56`; its low byte is 0 at this N), 49.

use std::hint::black_box;
use std::sync::Arc as Handle;

const N: i64 = 100_000_000;
const SLOTS: usize = 8;

fn main() {
    let root = Handle::new(1_000_003i64);
    let mut ring: [Option<Handle<i64>>; SLOTS] = Default::default();
    let mut acc: u64 = 0;
    for i in 0..N {
        let slot = (i % SLOTS as i64) as usize;
        if ring[slot].is_some() {
            ring[slot] = None;
        } else {
            ring[slot] = Some(Handle::clone(&root));
        }
        black_box((&root, &ring));
        acc = acc
            .wrapping_mul(31)
            .wrapping_add((Handle::strong_count(&root) as u64).wrapping_mul(*root as u64));
    }
    drop(ring);
    drop(root);
    std::process::exit((acc >> 56) as i32);
}
