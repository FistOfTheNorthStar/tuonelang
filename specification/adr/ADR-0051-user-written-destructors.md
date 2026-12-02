# ADR-0051: User-written destructors — what dropping does today, and a compiler-known `Drop`

- **Status:** proposed
- **Date:** 2026-12-01

## Context

v0 drop glue is compiler-generated only. The deferral is written down in four
places:

- **ADR-0003 item 9:** "User-written destructors are deferred (new Q-0011)";
  item 6 adds that panics abort without running destructors.
- **`ownership.md` §14:** drop glue is "entirely compiler-generated (fields in
  declaration order, wrappers as in §12), so dropping can never run user code,
  observe partially-moved state, or panic". The same paragraph says stdlib
  resource types (files, sockets, …) release their resource in their
  destructor. No such type exists yet (E2 below).
- **ADR-0028**, "User destructors remain out": dropping a `Box[T]` runs no
  user code. Its Stage B made the `Box` pointee glue out of line, one function
  per pointee type, so a recursive type's glue is finite.
- **ADR-0032**, "What this ADR does not propose", lists "a user `Drop`
  (Q-0011)". Its Stage B landed: interfaces and impls type-check and lower,
  and a member is called by its path (`Area::area(p)`). Stage C, where bounds
  are enforced and generic bodies call members, has not landed.

`open-questions.md` tracks the question as **Q-0011**. It **blocks**
"stdlib resource types beyond compiler-known ones; any user RAII guard
pattern". The question names the receiver mode, what a destructor body may
do (move out of `self`, panic) and how destructors meet partial moves. The
issue adds purity (a destructor inside a spec), ordering guarantees, `par_map`
workers and out-of-line glue for recursive types.

This ADR records what the compiler does today, sets out four options,
answers each design point for a `Drop` interface, and recommends one answer
for the owner to approve. It decides nothing on its own and changes no
compiler behaviour.

### What the compiler does today

Probed against commit `07c4fb5` (`origin/main`, 2026-12-01) with the debug
`tuo` built from it (`cargo build -p tuo-cli`).

| | |
|---|---|
| OS | macOS 27.0.1, arm64 (Apple Silicon) |
| `cc` | Apple clang 21.0.0 |
| LLVM | 22.1.3 behind the Homebrew `llvm@21` prefix |
| `rustc` | 1.97.0 |

**Engines.** "Interpreter" is `main` run on `tuo_mir_interp::Interpreter`
over the verified MIR, as `codegen_three_way.rs` does. "Cranelift" is
`tuo run` (and, in the tests, `tuo build` then the executable), "LLVM" is
`tuo run --release`. `tuo spec` and `tuo check` are named where they apply.
The interpreter performs no effects (`mir.md` §8): the first `Statement::Effect`
it reaches is a `TrapKind::Internal` ("effect `open` reached the
interpreter"). So a program that opens a file runs on the two backends only.

Every outcome below is pinned by `crates/tuo-cli/tests/drop_glue_probe.rs`,
named per probe. No probe found a crash, a hang, an engine disagreement or a
wrong diagnostic, so **no follow-up issue was filed** and every probe is
asserted.

#### E1. A struct holding handles releases none of them when it is dropped

```tuo
struct Holder { name: String, fd: Int, sock: Int, ch: Int, m: Int }

fn hold_and_drop() -> Seen {
    let h = Holder {
        name: std::string::from_str("holder"),
        fd: std::rt::open("tuo-q0011-scratch.tmp", 1),
        sock: std::rt::listen(0),
        ch: std::rt::chan_new(),
        m: std::rt::mutex_new(),
    };
    let _ = std::rt::chan_send(h.ch, 5);
    let _ = std::rt::mutex_lock(h.m);
    Seen { fd: h.fd, sock: h.sock, port: std::rt::bound_port(h.sock), ch: h.ch, m: h.m }
}
```

The `String` field makes `Holder` non-`Copy`, so it has a real drop: its MIR
ends `drop _9` (the local `h`) and calls nothing. After it returns, `main`
checks, step by step (the exit status names the first failed step):

| Observation after `h` is dropped | Meaning | Cranelift | LLVM |
|---|---|---|---|
| Control first: `open` then `close`, then `open` again returns the same number | POSIX hands out the lowest free descriptor | holds | holds |
| `open` returns a number **different** from `h.fd` | the descriptor is still taken | holds | holds |
| `bound_port(h.sock)` is unchanged and `connect("127.0.0.1", port)` succeeds | the socket still listens | holds | holds |
| `chan_recv(h.ch)` returns the 5 sent before the drop | the channel is alive, with its contents | holds | holds |
| `mutex_unlock(h.m)` returns 0 | the mutex is still locked | holds | holds |

Exit status 0 on both backends: **nothing is released**. The interpreter does
not run the program (it traps `Internal` at the first `open`). The program
then closes everything and removes its file.

Pinned by `a_dropped_struct_releases_none_of_the_handles_it_holds` and
`the_interpreter_does_not_run_an_effectful_program`.

#### E2. A handle is a plain `Copy` `Int`

In `crates/tuo-types/src/check.rs`, `Builtin::RtOpen` is `(Str, Int) -> Int`,
`RtListen` is `(Int) -> Int`, and `Builtin::RtChanNew | Builtin::RtMutexNew`
is `() -> Int`. No distinct handle type exists. `tuo check` accepts:

```tuo
struct File { fd: Int }

fn close_it(take f: File) -> Int {
    std::rt::close(f.fd)
}

fn main() -> Int {
    let fd: Int = std::rt::open("tuo-q0011-twice.tmp", 1);
    let ch: Int = std::rt::chan_new();
    let m: Int = std::rt::mutex_new();
    let f = File { fd: fd };
    let g = f;                     // a copy: File's only field is Copy
    let first = close_it(f);       // 0
    let second = close_it(g);      // -1: the descriptor was already closed
    ...
}

fn mixed() -> Int {
    std::rt::chan_send(std::rt::open("tuo-q0011-never.tmp", 0), 1) + std::rt::close(std::rt::chan_new())
}
```

- A struct that wraps a descriptor is itself `Copy` (Constitution §21 derives
  `Copy` from the fields). `let g = f;` lowers to `_3 = copy _2`, and `main`'s
  MIR has no `drop` at all. Both backends close the descriptor twice; the
  second `close` fails. Exit 0 on Cranelift and LLVM.
- A descriptor passes where a channel is expected, and a channel where a
  descriptor is expected (`mixed`). There is one type for every handle.

So a destructor has nothing to attach to today: a handle is an `Int`, and a
struct of handles is `Copy`, so it is never dropped. Pinned by
`handles_are_plain_copy_ints_to_the_checkers`.

#### E3. A user `interface Drop` is accepted in every receiver mode and never called

`Drop` is not a reserved name. For `<mode>` in `in`, `mut` and `take`:

```tuo
struct Guard { id: Int, name: String }

interface Drop {
    fn drop(<mode> self);
}

impl Drop for Guard {
    fn drop(<mode> self) {
        let _ = 1 / (self.id - self.id);   // traps if it ever runs
    }
}

fn make(take id: Int) -> Int {
    let g = Guard { id: id, name: std::string::from_str("g") };
    g.id
}

spec make {
    then make(7) == 7;
}
```

| Receiver | `tuo check` | `tuo spec` | Interpreter | Cranelift | LLVM | MIR of `make` |
|---|---|---|---|---|---|---|
| `in self` | accepted, no diagnostic | 1 passed | returns 7 | 7 | 7 | `drop _4` (`g`), no call |
| `mut self` | accepted, no diagnostic | 1 passed | returns 7 | 7 | 7 | `drop _4` (`g`), no call |
| `take self` | accepted, no diagnostic | 1 passed | returns 7 | 7 | 7 | `drop _4` (`g`), no call |

The destructor would divide by zero, and no engine traps, so none calls it.
A second program swaps the body for `std::rt::write(1, "dropped\n")` and adds
`explicit()`, which calls `Drop::drop(g)` by its path once. On both backends,
for all three modes, stdout is exactly `dropped\n` (the explicit call) and the
exit is 10: the implicit drop of `g` in `make` wrote nothing.

A `Drop` impl on a type whose fields are all `Copy` is accepted too, and the
type stays `Copy`:

```tuo
struct Fd { fd: Int }
impl Drop for Fd { fn drop(take self) { let _ = std::rt::write(1, "closed\n"); } }

fn main() -> Int {
    let a = Fd { fd: 3 };
    let b = a;
    Drop::drop(a);
    Drop::drop(b);
    a.fd + b.fd          // a is still readable after `take self`
}
```

Both backends print `closed` twice and exit 6. Pinned by
`a_user_drop_impl_is_accepted_in_every_receiver_mode_and_never_called` and
`a_type_with_a_user_drop_can_still_be_copy`.

#### E4. A partially moved struct drops its residue

```tuo
struct Pair { left: String, mid: Int, right: String }

fn keep_left(take p: Pair) -> String {
    let l = p.left;
    l
}

fn split() -> Int {
    let p = Pair { left: std::string::from_str("ab"), mid: 1, right: std::string::from_str("xyz") };
    let r = p.right;
    std::string::len(r) * 10 + p.mid
}
```

`tuo debug mir`: `keep_left` ends `_1 = move _0.0; drop _0.2`, so only
`right` is dropped. `split` ends `drop _4` (`r`), `drop _3.0` (`p.left`). The
`Int` field gets no drop. This is `ownership.md` §11, "Partial moves drop the
residue", exactly: `drop_residue` in `tuo-mir/src/lower.rs` walks the fields
the moves name and drops the rest. All three engines return 35. Pinned by
`a_partially_moved_struct_drops_only_its_residue`.

#### E5. Drop order

The order of `drop` statements in `tuo debug mir`:

| Function | Body | `drop` statements, in order |
|---|---|---|
| `locals` | `let first`, `let second`, `let third`, three `String`s | `third`, `second`, `first` |
| `fields` | `let t = Three { a: String, b: Array[Int], c: String }` | `t` (one statement) |
| `temps` | `let n = std::string::len(std::string::from_str("abc")); let keep = …;` | `keep`, then the temporary `"abc"` |

- **Locals** drop in reverse declaration order, as §11 says.
- **A struct** is one `drop`. Its fields' order is inside the backends' glue:
  both walk the struct's fields in declaration order (`heap_struct_fields` in
  `tuo-codegen-cranelift`, matching `abi.md` "Destruction"). The interpreter
  discards the whole value at once (`read_place_moving`). No engine can show
  field order today, since dropping runs no user code.
- **A temporary** is dropped at the **end of its scope**, after `keep`, not at
  the end of its statement as `ownership.md` §11 states. `tuo-mir`'s module
  doc says so ("Temporaries are dropped at the end of their enclosing scope,
  which is unobservable in v0"). It is unobservable today. With destructors it
  would not be, so it is a prerequisite below.

All three engines return 11. Pinned by `drop_order_in_the_mir`.

#### E6. A trap with owned values live runs no drop

```tuo
fn boom(take d: Int) -> Int {
    let o = Owner { name: std::string::from_str("live"), items: std::array::empty() };
    let s = std::string::from_str("also live");
    let q = 10 / d;
    q + std::string::len(o.name) + std::string::len(s)
}

fn main() -> Int {
    boom(0)
}
```

The MIR's `_7 = div(const 10_i64, copy _0)` is the trapping operation, and
both drops (`s`, then `o`) follow it on the one path that returns. There is
no cleanup block and no unwind edge. The interpreter traps
(`DivisionByZero`), and both backends print `tuo: trap: division by zero` and
abort with the trap status (134 as the shell reports it). This is §11's "Panics abort" and ADR-0003 item 6. Pinned by
`a_trap_with_owned_values_live_runs_no_drop`.

#### E7. Drops inside a `spec` and on a `par_map` worker

```tuo
// Guard has the effectful user Drop from E3 (`take self`, writes "dropped").
fn build(take n: Int) -> Int {
    let g = Guard { id: n, name: std::string::from_str("spec") };
    let words = std::string::from_str("owned");
    g.id + std::string::len(words)
}

spec build {
    then build(1) == 6;
}

fn worker(take x: Int) -> Int {
    let g = Guard { id: x, name: std::string::from_str("worker") };
    let label = std::string::from_str("abc");
    g.id + std::string::len(label)
}

fn main() -> Int {
    let tasks: Array[Int] = [1, 2, 3];
    let out = std::rt::par_map(worker, tasks, 3);
    std::array::get(out, 0) + std::array::get(out, 1) + std::array::get(out, 2)
}
```

- **Spec.** `tuo check` raises no `R0007`, and `tuo spec` passes: the
  interpreter drops `words` and `g` (its MIR: `drop words`, `drop g`) and
  runs nothing else. The effectful `Drop::drop` is never reached, so the
  purity gate never sees it. When a spec's function **calls** `Drop::drop(g)`
  by its path instead, `tuo check` refuses it with `R0007`: "spec `release`
  reaches the effectful function `app::release`". The gate follows explicit calls to
  interface members (`static-semantics.md` §3.6). It would have to follow
  drops too once glue can call a destructor.
- **`par_map`.** `worker`'s own MIR drops `label`, then `g`, before it
  returns, so each worker drops its values on its own thread, before the join.
  `par_map` (`effect par_map(const fn sym…, const 3_i64, borrow _4)`) moves
  only the `Copy` `Int` tasks and results across, and `main` drops `out` and
  `tasks` on the main thread after the join. Both backends exit 15 with empty
  stdout: no destructor ran on either side. The interpreter does not run
  `main` (`par_map` is an effect).

Pinned by `values_dropped_in_a_spec_and_on_a_par_map_worker_run_no_user_code`.

#### E8. Inline and out-of-line glue

```tuo
struct Node { value: Int, label: String, next: Option[Box[Node]] }
struct Flat { label: String, items: Array[Int] }
```

The MIR has one `drop` per value in both cases; the difference is in the
backends. `nm` on the executables:

| Program | Cranelift (`tuo build`) | LLVM (`tuo build --release`) |
|---|---|---|
| a five-node `Option[Box[Node]]` list | `t _tuo_glue_drop_1` (and `t _tuo_glue_copy_0` for `boxed::get`) | one `t _tuo.glue.drop.Struct(SymbolId(…), [])` |
| a local `Flat` | no glue symbol | no glue symbol |

So the `Box` pointee glue is an out-of-line function per pointee type,
calling itself through the next box (ADR-0028 Stage B), and every other drop
is expanded inline at its `drop` site (`lower_drop` → `emit_heap_glue`). All
three engines return 4 and 4. A 10^6-node list's drop overflows the native
stack and is the defined stack-overflow trap, already pinned by
`stack_overflow.rs`'s `dropping_a_very_long_box_chain_traps_rather_than_crashing`.
Pinned here by `box_pointee_glue_is_out_of_line_and_other_glue_inline`.

### What the evidence means

1. Nothing in v0 can release a resource at a drop, because no resource is a
   value with a drop: every handle is a `Copy` `Int`, and a struct of handles
   is `Copy` too (E1, E2). `ownership.md` §14's sentence about stdlib
   resource types describes types that do not exist.
2. A user can already write `interface Drop` and `impl Drop for T` today, in
   any receiver mode, and the compiler treats it as an ordinary interface
   (E3). A compiler-known `Drop` would change the meaning of programs that
   compile today, so its name has to be reserved first.
3. The drop machinery a destructor would plug into is already static and
   deterministic: residue drops after partial moves (E4), reverse declaration
   order (E5), no drop on a trapping path (E6), and per-type out-of-line glue
   for boxes (E8). The exceptions are temporaries, which drop at the end of the
   scope instead of the end of the statement (E5), and `Copy` types, which are
   never dropped (E2, E3).

## Options

### (a) Status quo: compiler-generated glue only, explicit `close`

Keep §14 as it is. Resources are released by calling `close`, `chan_close`
and so on. Optionally add a lint for a handle that is never released.

- **Costs:** nothing to build. A lint is hard to make useful: a handle is an
  `Int` (E2), so the lint would have to track which `Int`s came from `open`,
  `listen` or `chan_new`, through struct fields, arrays and calls. It would be
  a heuristic with false positives and negatives, and it would not catch a
  double close through a copied struct (E2).
- **Breaks:** nothing. Q-0011's "Blocks" stay blocked: no RAII guard, and no
  stdlib resource type that releases itself, so §14's promise stays false.

### (b) Compiler-known resource types in the standard library, no user hook

Give `open`, `listen`, `accept`, `connect`, `chan_new` and `mutex_new`
distinct, non-`Copy` result types (`File`, `Socket`, `Chan`, `Mutex`), whose
compiler-generated glue calls the matching release. Users get no hook.

- **Costs:** new builtin types in the type checker; glue in MIR, the
  interpreter and both backends for each one; new signatures for every
  `std::rt` handle builtin and for the catalog modules built on them
  (`std::fs`, `std::net`, `std::sync`); an ABI version bump.
- **Breaks:** every program that stores a handle in an `Int`, which is every
  effectful example, benchmark and catalog module. It also breaks the
  pattern `examples/router` relies on: `par_map` workers race `accept` on one
  shared listener, which works because "a descriptor is an `Int`" and only
  `Copy` values cross (ADR-0007). A non-`Copy` `Socket` cannot cross, so the
  router would need a raw-descriptor escape. User RAII guards (a lock guard,
  a temp-file remover, a pool slot) remain impossible.

### (c) A compiler-known `Drop` interface, spelled with ADR-0032's `interface`/`impl`

`Drop` becomes a reserved interface in the prelude. A user writes
`impl Drop for T { fn drop(take self) { … } }`, and the compiler-generated
glue for `T` calls it at every drop site of a `T`.

- **Costs:** the largest of the four. Every stage changes (the staged list
  below), §14's guarantee changes (dropping may now run user code and may
  trap), and the spec purity gate must follow drops. It also needs the two
  prerequisites from the evidence: temporaries must drop at the end of their
  statement, and a type with a destructor must not be `Copy`.
- **Breaks:** programs that already declare their own `interface Drop` (E3)
  must rename it. Nothing else: a type without an impl keeps exactly the glue
  it has today. Standard-library resource types become ordinary tuonelang
  (`struct File { fd: Int }` with `impl Drop for File`), and the raw `Int`
  builtins stay for code like the router's.

### (d) A linear "must be consumed" marker instead of a destructor

Mark a type as linear (for example `#[must_consume] struct File { fd: Int }`).
The ownership checker refuses every place where a value of that type would be
dropped implicitly: the value must be moved into a consuming function on
every path. No user code ever runs at a drop site.

- **Costs:** the drop sites are already known statically (MIR elaboration
  emits them from the checker's initialization states), so the check itself is
  a new `O` diagnostic at each would-be drop, and the derived `Copy` must be
  suppressed for a linear type. But every container and wrapper needs a rule:
  an `Array[File]` cannot be dropped and must be drained; a `Box[File]` must be
  consumed with `boxed::into`; a generic function that drops its `T` cannot
  be instantiated at a linear type, and that refusal would surface at
  monomorphization, after `check`, unless the front end learns to track it.
  `Shared[File]` would have to be refused outright.
- **Breaks:** nothing that exists. But every early `return`, `?` and `break`
  out of a scope that owns a linear value must release it first, by hand. That
  is the boilerplate RAII exists to remove, and it is exactly the code that
  people and models get wrong. §21's RAII promise of "predictable resource
  release" is replaced by "predictable refusal".

## The design points for a `Drop` interface

These answer the issue's questions for option (c). They are the design the
recommendation proposes.

### Receiver mode: `take self`

The destructor is `fn drop(take self);`, returning `()`.

- With **`take self`**, the body owns the whole value, so it may move fields
  out of `self` (hand a buffer back to a pool, return a descriptor to a
  table), which `ownership.md` §9 already allows for an owned place. Whatever
  is left of `self` at the end of the body is dropped **field by field**,
  never through `Drop` again, so the destructor does not recurse. This is the
  existing residue drop (E4) applied to `self`.
- **`mut self`** (Rust's `&mut self`) cannot move anything out of `self`:
  moving out of a `mut` borrow is `O0003`. That is why Rust needs
  `Option::take` and `ManuallyDrop` inside destructors.
- **`in self`** cannot change the value, and gives the destructor nothing a
  `take` receiver does not.
- `take self` also makes the explicit call meaningful: `Drop::drop(x)` moves
  `x`, so it is the spelling of "release this now", and no implicit drop
  follows on that path. A drop on only one branch is already `O0008` (E4's
  no-drop-flags rule), so an early explicit drop never needs a flag.

### What the body may do

- **Read and move fields out of `self`**: yes, as above.
- **Call effects**: yes. Releasing a descriptor is an effect, and that is
  the point. A destructor that calls an effect makes every drop of its type
  an effect for the purity gate (below).
- **Trap**: yes. There is no unwinding, so a trap inside a destructor is like
  any other trap (§24, ADR-0003 item 6): the process aborts with the trap
  status, and no further destructor runs, neither the rest of this value's
  fields nor any other pending drop. There is no "panic while dropping" state
  and no double-panic rule, because nothing continues after a trap. The
  operating system reclaims descriptors at exit, as it does after any trap
  today (E6).
- **Report an error**: no. The destructor returns `()`. A type whose release
  can fail in a way the caller must see offers an ordinary consuming function
  (`fn close(take f: File) -> Int`) beside its destructor, built with the
  pattern below. §20's fallibility stays in ordinary functions.
- **`std::rt::exit`** terminates without running pending destructors, as a
  trap does. That is today's behaviour, and a destructor does not change it.

### Partial moves

A value of a type with a destructor **cannot be partially moved**, except
`self` inside its own `drop` body. Moving a field out of such a value anywhere
else, or destructuring it with a `let` or `match` pattern that moves a field,
is a new ownership diagnostic.

The reason is "no hidden drop flags" (`O0008`/`O0009`). A destructor needs a
whole value. After a partial move, the residue drop (E4) would drop the
remaining fields and silently skip the destructor, or the compiler would need
a flag to remember that the destructor must not run. Refusing the partial move
keeps every drop site static.

A type that needs a consuming function which returns an error, without its
destructor running afterwards, writes it with assignment, which is not a
partial move: `fn close(take f: File) -> Int { let fd = f.fd; f.fd = 0 - 1; std::rt::close(fd) }`,
with a destructor that skips a negative descriptor. Copying `f.fd` out is
allowed, because `Int` is `Copy`. This is the one pattern the cheat sheet
would teach.

### Before or after the fields' glue

The destructor runs **first**, on the whole value. Then whatever is left of
`self` is dropped field by field in declaration order (`abi.md`
"Destruction"), each field by its own glue, including its own destructor. This
is the only order in which the destructor can read its fields.

### `Copy`

A type with a `Drop` impl is **never `Copy`**. Today `Copy` is derived from the
fields (Constitution §21), and E3 shows a `Drop` impl on an all-`Int` struct is
accepted and the struct stays `Copy`: a destructor there would run once per
copy and close the same descriptor twice (E2). So writing `impl Drop for T`
removes `T`'s derived `Copy`, and so does containing such a type as a field.
Every existing type keeps its `Copy` status, since none has a compiler-known
`Drop` today.

## Purity: a destructor inside a `spec` (`R0007`)

A **spec** that would run an effectful destructor is refused at `check` time
with **`R0007`**, as any spec that reaches an effect is. The effect
computation of `static-semantics.md` §3.6 gains one edge: a function that may
drop a value of type `T` reaches `T`'s drop glue, and that glue is effectful
iff `T`'s `Drop` impl is effectful or one of its fields' glue is. "May drop" is
taken conservatively, from the types of every owned local, temporary and
`take` parameter in the body. Over-approximation can only refuse, never wrongly
accept, as the gate's existing rule for function values does.

E7 shows why the edge is needed: today the gate follows the explicit call
`Drop::drop(g)` and refuses the spec, but it never sees a drop. A destructor
with no effect (a guard that checks an invariant and traps) stays usable in
specs: the interpreter runs it like any pure function, under the sandbox's fuel
and recursion limits. A spec can build a value whose destructor is effectful
without any effect (`File { fd: 3 }` is a plain struct literal), which is why
the gate has to follow the drop and not only the call that opened the handle.

## Drop order guarantees

What would be promised, once a destructor can observe order:

| What | Order | Today |
|---|---|---|
| Locals of one scope | reverse declaration order | promised in §11, observed (E5) |
| Early exits (`return`, `?`, `break`, `continue`) | the exited scopes, innermost first, each in reverse declaration order | promised in §11 |
| Temporaries | at the end of their enclosing statement, in reverse creation order | promised in §11, **not** what MIR does (E5): must be fixed first |
| Assignment `place = new` | `new` evaluated, then the old value dropped, then the store | promised in §11 |
| A struct | its destructor, then its fields in declaration order | fields in declaration order (`abi.md`); the destructor is new |
| An enum | its destructor, then the active variant's fields in declaration order | as for a struct |
| `[T; N]` and `Array[T]` | elements from index 0 upward, then the storage | `mir.md` `Drop`, both backends' element loop |
| `Box[T]` | the pointee (its destructor, then its fields), then the allocation | `abi.md` "Destruction" |
| `std::array::set` | the old element is dropped when it is replaced | ADR-0016 |
| A partially moved value | only possible for `self` inside `drop`; the residue in declaration order | E4 |

**Left unspecified:** the order in which `Map` values are dropped (the shim
owns its layout; a struct value cannot be a map value yet, ADR-0023), the order
across `par_map` workers (each runs on its own thread), and anything on a
trapping or `exit` path, where nothing is dropped.

## `par_map` workers

- **May a value with a destructor cross?** No. `par_map` moves only `Copy`
  values across the thread boundary (ADR-0007, `static-semantics.md`'s
  `par_map` row): `Int` tasks in, `Int` results out, and a `Copy` code
  pointer. A type with a destructor is never `Copy`, so it cannot be a task
  or a result. Nothing in this ADR widens what crosses.
- **Which thread runs the destructor?** The thread that owns the value at its
  drop site. A value a worker builds is dropped by the worker's own function
  before it returns, so on the worker's thread, before the join (E7). The
  tasks array and the results are owned by the caller and dropped on the
  caller's thread after the join.
- **How does the no-data-race property survive?** No value with a destructor
  is ever reachable from two threads, so a destructor only ever touches its own
  value. A destructor that releases a runtime handle (a channel, a mutex) goes
  through the runtime's own locking, which ADR-0015 already made race-free
  for handles shared as `Int`s. If ADR-0034 later lets owned values cross, the
  rule carries over: the destructor runs on the thread that owns the value at
  its drop.

## Out-of-line glue for recursive `Box` types

A type with a destructor that is reachable through a `Box` gets the
destructor call inside ADR-0028's existing per-type glue function. The
out-of-line glue for a pointee type `T` becomes: call `T`'s destructor on the
pointee in place (the `take` argument is passed by pointer to the
caller-owned copy, `abi.md`, so the pointee is not moved out of the box), then
drop what is left of it field by field, then free the allocation. A
recursive list's glue still calls itself through the next box, so it stays one
function per type.

Recursion depth: each node now costs its destructor's frame on top of the glue
frame, so a destructor makes a long chain overflow sooner than today's
10^6-node list (E8). The overflow stays the defined stack-overflow trap
(ADR-0028, ABI 14), on the main thread and on workers. An iterative drop is
still not promised. With a destructor it would also have to fix an order for
the nodes' destructors, which is the head first, as the recursive glue already
runs them.

Non-recursive types keep inline glue, with the destructor call inlined at the
drop site like any other call.

## Fit with what is frozen or accepted

| Constraint | (a) status quo | (b) resource types | (c) `Drop` | (d) linear |
|---|---|---|---|---|
| Constitution §21 (single owner, RAII, `Copy` derived, reverse-declaration drops; frozen) | unchanged; RAII releases nothing | RAII for builtin types | RAII for every type. `Copy` stays derived, with one more rule: a `Drop` type is not `Copy` | no RAII release; implicit drops of linear types refused |
| Constitution §26 (`unsafe` boundary; frozen) | unchanged | unchanged | unchanged: a destructor is safe code with an owned, whole `self`, and needs no `unsafe` | unchanged |
| ADR-0003 item 9 (user destructors deferred) | stays | stays | lifted by this ADR on acceptance | stays; a different mechanism |
| `ownership.md` §11 (drop order, residue drops, panics abort) | unchanged | unchanged | unchanged, except that residue drops no longer apply to `Drop` types outside their destructor, and temporaries must drop at the end of their statement as §11 already says | unchanged, plus a new refusal |
| `ownership.md` §14 ("dropping can never run user code, observe partially-moved state, or panic") | true, but its stdlib sentence stays false | true; the stdlib sentence becomes true | rewritten: dropping may run user code and may trap; it still never observes partially-moved state | true |
| `Shared` cycles leak (§12) | nothing to run | a leaked handle is never released | a leaked cycle's destructors never run; that is a resource leak, still safe, and documented, not checked | a linear value inside `Shared` must be refused |
| ADR-0032 (user `Drop` on its "not proposed" list; generic member calls are Stage C) | — | — | `Drop` is compiler-known, not an ordinary interface: glue calls the destructor of a concrete type, after monomorphization on the native path, so it does not need Stage C. Bounds on `Drop` stay out | — |

## Recommendation

**Option (c): a compiler-known `Drop` interface with a `take self`
receiver**, as the design points above set out:

1. `Drop` is reserved and compiler-known: `interface Drop { fn drop(take self); }`,
   with at most one impl per type (ADR-0032 coherence), on a struct or enum
   declared in the same module.
2. The destructor runs first, on the whole value, at every drop site of the
   type, then the rest of `self` is dropped field by field in declaration
   order.
3. A type with a destructor, or containing one, is never `Copy`.
4. A value of such a type cannot be partially moved, except `self` inside its
   own destructor.
5. The body may move out of `self`, call effects and trap. A trap aborts with
   no further drops.
6. Dropping a value whose destructor is effectful is an effect: a spec that may
   do it is `R0007` at `check` time.
7. Values with destructors never cross `par_map`. A destructor runs on the
   thread that owns the value at its drop.
8. The `Box` pointee glue calls the destructor inside its existing out-of-line
   function. Stack overflow stays the defined trap.
9. Temporaries drop at the end of their statement, as §11 says, before any
   destructor can observe it.

**Why.** Only (c) answers both halves of Q-0011's "Blocks": user RAII guards
and standard-library resource types, which become ordinary tuonelang types
over today's `Int` handles, as ADR-0038 already makes the library. It keeps
every drop site static: no drop flags, no unwinding, no partial state visible
to user code. Programs without a `Drop` impl compile exactly as today. (b)
breaks every effectful program and the router's shared listener, and still
leaves users without a hook. (d) keeps §14 intact, but it turns every
early exit into hand-written cleanup, which is the code that people and models
most often get wrong. (a) leaves §14's promise false.

**What it costs.** §14's guarantee is weaker: a drop site can now run user code
and can trap. Programs that declare their own `interface Drop` today must
rename it. The purity gate, the ownership checker, MIR elaboration, the
interpreter, both backends and the cheat sheet all change, in the order below.
And a destructor adds a call per drop of its type, and a frame per level of a
recursive box chain.

## Staged implementation

For a later implementation, after acceptance. Each stage is one PR. The
stages are numbered so they are not confused with ADR-0032's lettered ones.
Until Stage 3 lands, `tuo build` and `tuo run` refuse a program with a `Drop`
impl, naming the type, as the backends already refuse what they cannot lower.
So the interpreter running destructors (Stage 2) never disagrees with a
backend that does not.

- **Stage 0, prerequisites.**
  - **MIR drop elaboration:** drop temporaries at the end of their enclosing
    statement, in reverse creation order, as `ownership.md` §11 says, instead
    of at the end of the scope (E5). Golden MIR tests in `tests/mir/golden/`.
  - **Diagnostics:** reserve the name: a user `interface Drop` becomes a
    resolution error with a rename suggestion, announced one release ahead.
- **Stage 1, the front end.**
  - **Type checker:** `Drop` in the prelude; impl only for a non-generic
    struct or enum in the same module; the receiver must be `take self`; a
    type with a destructor, or with a field that has one, is not `Copy`; the
    §3.6 effect computation gains the drop edge, so `R0007` covers effectful
    destructors.
  - **Ownership checker:** a new `O` diagnostic for a partial move or a moving
    destructure of a `Drop` type outside its own destructor, pointing at the
    move, with the assignment pattern as its suggestion.
  - **Diagnostics:** the new codes in `ownership.md` §15 and the diagnostics
    catalog.
- **Stage 2, MIR and the interpreter.**
  - **MIR drop elaboration:** a `Drop` of a type with a destructor calls it
    (a `Statement::Call` to the impl's function, then field-wise residue
    drops), and inside the destructor `self`'s residue is dropped field by
    field. `tuo_mir::verify` checks that no `Drop` of a `Drop` type is
    elaborated twice.
  - **Interpreter:** runs the destructor at `Statement::Drop`. It keeps
    generic MIR and its aggregates carry no type (`Value::Aggregate`), so a
    drop inside a generic body needs the instance type: either the drop is
    elaborated per instance, or the interpreter carries the type to the drop.
    That choice is this stage's own design decision.
- **Stage 3, the backends and the runtime.**
  - **Both backends:** `lower_drop` and `emit_heap_glue` call the destructor
    before the field glue, for locals, array elements (index 0 first),
    `Option`/enum payloads and `Box` pointees, the last inside the existing
    out-of-line glue function.
  - **Runtime:** no new shim is needed for structs, arrays and boxes. A map
    value with a destructor waits for struct map values (ADR-0023); the map
    shim's `drop_value` callback already carries glue.
  - **ABI version:** bumped, since drop glue now calls user functions and the
    glue functions' contents change (`abi.md` "Destruction").
  - **Three-way tests:** destructors with observable effects, pinned on all
    engines that can run them, and the `drop_glue_probe.rs` cases updated
    where they change.
- **Stage 4, the library and the docs.**
  - **Standard-library resource types:** `std::fs::File`, `std::net` sockets,
    `std::sync` channel and mutex guards, written in tuonelang over the
    `std::rt` `Int` builtins, each with a destructor and a consuming
    `close`. The `Int` builtins stay.
  - **Cheat sheet:** the `Drop` impl, the `take self` receiver, the no
    partial move rule, and the consuming-`close` pattern, with each sample
    compiled by `cheatsheet_command.rs`.
  - On acceptance of the whole: `ownership.md` §14, `mir.md`, `abi.md`, the
    Constitution's §21 `Copy` rule, and Q-0011 resolved.

## Benchmark plan

The measurements for the point where behaviour changes, Stage 3. Not run by
this ADR. Each is fastest of five after a warm-up, through the lab's
`lab::runtime` harness (`benchmarks/runtime/README.md`).

1. **Release by destructor against release by hand.** The `file-io` workload
   (`benchmarks/runtime/programs/tuo/file-io.tuo`, C peer
   `benchmarks/runtime/programs/c/file-io.c`) as it is, with explicit
   `std::rt::close`, against a copy that holds each descriptor in a `File` with
   a destructor and lets it drop. Both must make the same system calls and exit
   240. The `channels` workload (`channels.tuo` and `channels.c`) the same way,
   with a channel guard. Gate: the destructor version within **3%** of the
   explicit one on both backends. The C peer stays the reference.
2. **Types without a destructor pay nothing.** The `allocation` workload
   (`allocation.tuo`, C peer `allocation.c`) and a new drop-heavy loop that
   builds and drops a struct of two `String`s and an `Array[Int]` 10^6 times,
   built before and after Stage 3. Gate: identical object code for the loop's
   function on both backends (compared with `objdump`), not only equal timing.
3. **Recursive glue.** `binary-trees` (C, Go and Rust peers) before and after,
   and the deepest `Box` list that drops without the stack-overflow trap, with
   and without a destructor on the node type, on the main thread and on a
   `par_map` worker.

If gate 1 fails, the destructor call is inlined before the stage lands. If
gate 2 fails, the change is a regression and does not land.

## Consequences

- Q-0011 has evidence: today nothing is released at a drop, every handle is a
  `Copy` `Int`, and a user `Drop` impl compiles but never runs.
  `drop_glue_probe.rs` keeps each of those facts pinned until a stage changes
  it on purpose.
- If the recommendation is accepted, `ownership.md` §14 changes meaning: a drop
  site may run user code and may trap. Everything else in §11 holds, and
  temporaries are brought in line with it first.
- A `Drop` name collision is the one source change existing programs may
  need.
- Nothing changes for users until the stages land. This ADR adds one test file
  and no behaviour.

## What this ADR does not propose

- Implementing any part of the design, reserving the `Drop` name, or any new
  diagnostic or lint, including an unreleased-handle lint.
- Distinct handle types for the `std::rt` builtins, or changing their `Int`
  signatures.
- `Drop` bounds (`[T: Drop]`), generic or blanket `Drop` impls, a `Drop` impl
  for a type from another module, or user-written `Copy` impls.
- A destructor that returns a value or an error, unwinding, catching a trap,
  or running destructors on `std::rt::exit`.
- An iterative drop for long `Box` chains.
- Widening what may cross `par_map` (ADR-0034's question).
- Any change to ADR-0028, ADR-0032 or their staging.
- Running the benchmark plan.

## Decisions to approve

1. **Option (c)**: a compiler-known `Drop` interface, not the status quo, not
   compiler-known resource types alone, and not a linear marker.
2. The receiver is **`take self`**, the destructor returns `()`, and what is
   left of `self` at the end of its body is dropped field by field.
3. The destructor runs **before** the fields' own glue, which runs in
   declaration order.
4. A type with a destructor, or containing one, is **never `Copy`**.
5. A value with a destructor **cannot be partially moved**, except `self`
   inside its own destructor.
6. A destructor may call effects and may trap. A trap aborts with no further
   drops, and `exit` runs no destructors.
7. A drop that may run an effectful destructor is an effect, so `R0007`
   refuses a spec that may do it, at `check` time.
8. Values with destructors never cross `par_map`. A destructor runs on the
   thread that owns the value at its drop.
9. The drop order table above is the promise. `Map` value order and anything
   on a trapping path are left unspecified.
10. Temporaries drop at the end of their statement, as `ownership.md` §11
    says, fixed in MIR before any destructor lands.
11. The staged list and the benchmark gates above, with standard-library
    resource types written in tuonelang over the existing `Int` builtins.
