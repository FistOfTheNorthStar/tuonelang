//! The allocator shim's small-block pool, checked directly in C (ADR-0055).
//!
//! `tuo_runtime::alloc`'s pool is C, linked into every built binary. A block
//! handed out twice, a free list written into a live block, or a finished
//! thread's cache going missing would each surface as a wrong value or slow
//! growth somewhere else entirely, so this suite drives the real
//! [`alloc_runtime_c_source`] with `tests/alloc_pool.c`: random churn over
//! blocks whose bytes are checked, on one thread and on several at once, and
//! hundreds of `par_map`-shaped rounds that allocate on workers and free on
//! the main thread, which must stop taking memory from `malloc`.
//!
//! It runs under AddressSanitizer with UndefinedBehaviorSanitizer, and again
//! under ThreadSanitizer, where the toolchain has them.

use std::path::{Path, PathBuf};
use std::process::Command;

use tuo_runtime::alloc::{SMALL_MAX, ZERO_SIZE_SENTINEL, alloc_runtime_c_source};

/// Compile the shim and its checker in a fresh directory with `extra` flags;
/// `None` when `cc` could not (a sanitizer the toolchain lacks).
fn compile(name: &str, extra: &[&str]) -> Option<(PathBuf, PathBuf)> {
    let dir = std::env::temp_dir().join(format!("tuo_alloc_pool_{}_{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the scratch directory");
    let shim = dir.join("alloc_rt.c");
    let checker = dir.join("alloc_pool.c");
    std::fs::write(&shim, alloc_runtime_c_source()).expect("write the shim");
    std::fs::write(&checker, include_str!("alloc_pool.c")).expect("write the checker");
    let object = dir.join("alloc_rt.o");
    let exe = dir.join("alloc_pool");
    let cc = |args: &[&str], input: &[&Path], output: &Path| {
        Command::new("cc")
            .args([
                "-std=c11", "-O1", "-g", "-Wall", "-Wextra", "-Werror", "-pthread",
            ])
            .args(extra)
            .args(args)
            .args(input)
            .arg("-o")
            .arg(output)
            .status()
            .is_ok_and(|status| status.success())
    };
    // `<stdlib.h>` first, so the renames reach the shim's calls and not the
    // header's declarations.
    let renamed = dir.join("renamed.c");
    std::fs::write(
        &renamed,
        "#include <stdlib.h>\n\
         void *test_malloc(size_t size);\n\
         void test_free(void *ptr);\n\
         #define malloc test_malloc\n\
         #define free test_free\n\
         #include \"alloc_rt.c\"\n",
    )
    .expect("write the renaming wrapper");
    let sentinel = format!("-DTUO_SENTINEL={ZERO_SIZE_SENTINEL}");
    let small_max = format!("-DTUO_SMALL_MAX={SMALL_MAX}");
    let built = cc(&["-c"], &[&renamed], &object)
        && cc(&[&sentinel, &small_max], &[&object, &checker], &exe);
    if built {
        return Some((dir, exe));
    }
    let _ = std::fs::remove_dir_all(&dir);
    None
}

fn assert_ok(name: &str, (dir, exe): (PathBuf, PathBuf)) {
    let output = Command::new(&exe).output().expect("run the checker");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        output.status.success() && output.stdout == b"ok\n",
        "the allocator pool failed its checks ({name}):\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

#[test]
fn the_pool_keeps_live_blocks_intact_and_reuses_memory_across_threads() {
    let built = compile("plain", &[]).expect("the shim and its checker compile warning-free");
    assert_ok("plain", built);
}

#[test]
fn the_pool_is_clean_under_address_and_undefined_behavior_sanitizers() {
    let flags = ["-fsanitize=address,undefined", "-fno-sanitize-recover=all"];
    if let Some(built) = compile("asan", &flags) {
        assert_ok("address,undefined", built);
    }
}

#[test]
fn the_pool_has_no_data_race_under_thread_sanitizer() {
    if let Some(built) = compile("tsan", &["-fsanitize=thread"]) {
        assert_ok("thread", built);
    }
}
