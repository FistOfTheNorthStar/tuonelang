//! The language-provided builtin functions (ADR-0006 and ADR-0009 Stage A).
//!
//! These functions resolve without any declaration, exactly as the prelude's
//! `Option`/`Some`/`None` resolve without one: the **effect builtins** of
//! `std::rt`, the **pure `Str` builtins** of `std::str` (ADR-0006), and the
//! **pure allocator-core builtins** of `std::string` and `std::array`
//! (ADR-0009), the **pure float builtin** `std::float::sqrt` (ADR-0029), and
//! the **non-trapping integer builtins** of `std::int` (ADR-0031).
//! They are installed by [`resolve`](crate::resolve) as real
//! symbols in real, always-present modules — reached by ordinary path
//! resolution — and have **no tuonelang bodies**: the type checker knows
//! their fixed signatures, MIR lowering turns calls to them into dedicated
//! instructions, and the stdlib's loadable `.tuo` modules are a separate,
//! host-loaded mechanism.
//!
//! Because `std::rt`/`std::str`/`std::string`/`std::array` are real modules,
//! a user file declaring `module std::rt;` shares them, and redeclaring
//! `write` there is an ordinary `R0001` duplicate definition — the builtins
//! are not shadowable at their own paths (see
//! `specification/static-semantics.md` §2.4).

/// One language-provided builtin function.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Builtin {
    /// `std::rt::write(take fd: Int, in text: Str) -> Int` — write the
    /// `Str`'s bytes to file descriptor `fd`; returns bytes written, or a
    /// negative value on host error. Never traps. **Effectful.**
    RtWrite,
    /// `std::rt::read_byte(take fd: Int) -> Int` — read one byte from
    /// `fd`; returns `0..=255`, `-1` on end of input, or another negative
    /// value on host error. Never traps. **Effectful.**
    RtReadByte,
    /// `std::rt::exit(take code: Int) -> Int` — terminate the process with
    /// `code & 0xff` as the exit status. Declared as returning `Int` so it
    /// composes in expression position, but it **never returns**.
    /// **Effectful.**
    RtExit,
    /// `std::rt::write_string(take fd: Int, in s: String) -> Int` — write
    /// the owned `String`'s bytes to `fd` (the `String` is lent read-only
    /// for the call); returns bytes written, or a negative value on host
    /// error. Never traps. **Effectful.** (ADR-0009.)
    RtWriteString,
    /// `std::rt::read_into(take fd: Int, mut into: String, take max: Int) ->
    /// Int` — append the bytes of one host read, at most `max`, to `into`;
    /// returns how many arrived (`0` only when `max < 1`), `-1` on end of
    /// input, or another negative value on host error, exactly
    /// [`Self::RtReadByte`]'s codes. Never traps. **Effectful.** (ADR-0052.)
    RtReadInto,
    /// `std::rt::par_map(take f: fn(in T) -> R, in tasks: Array[T],
    /// take workers: Int) -> Array[R]` — apply the non-capturing function
    /// value `f` to every task, distributing the tasks round-robin over
    /// `workers` OS threads (task `i` runs on thread `i % workers`; a
    /// `workers` below 1 is treated as 1), and return the results **in task
    /// order**. A `Copy` task may also be passed `take`. The call joins every
    /// thread before returning (structured fork-join — nothing outlives the
    /// call), every task is lent read-only, and each thread writes only its
    /// own disjoint result slots — so no data race is expressible through it
    /// (ADR-0007, ADR-0034 D2). Deterministic in its result whenever `f` is
    /// pure. **Effectful** (spawning is a typed effect).
    RtParMap,
    /// `std::rt::par_map_with(take f: fn(in C, in T) -> R, in ctx: C,
    /// in tasks: Array[T], take workers: Int) -> Array[R]` —
    /// [`Self::RtParMap`] with one value lent read-only to every task, on
    /// every thread, without a copy (ADR-0034 D2). **Effectful.**
    RtParMapWith,
    /// `std::rt::now_nanos() -> Int` — the monotonic clock, in nanoseconds
    /// since an arbitrary process-local epoch; only differences are
    /// meaningful. Never traps. **Effectful** (non-deterministic).
    /// (ADR-0013.)
    RtNowNanos,
    /// `std::rt::random_byte() -> Int` — one cryptographically-secure random
    /// byte in `0..=255`, or `-1` when the platform CSPRNG is unavailable
    /// (ADR-0019 Stage B). Effectful: two calls need not agree, which is
    /// exactly the point, so `R0007` keeps it out of the spec sandbox.
    RtRandomByte,
    /// `std::rt::arg_count() -> Int` — the number of process arguments,
    /// including the program name (argv\[0\]). Never traps. **Effectful.**
    /// (ADR-0013.)
    RtArgCount,
    /// `std::rt::arg_byte(take i: Int, take j: Int) -> Int` — byte `j`
    /// (`0..=255`) of process argument `i`, or `-1` when `i` is out of
    /// range or `j` is past that argument's end. Never traps.
    /// **Effectful.** (ADR-0013.)
    RtArgByte,
    /// `std::rt::open(in path: Str, take mode: Int) -> Int` — open the file
    /// at `path`; returns a file descriptor (`>= 0`), `-2` when the path
    /// does not exist, or another negative value on host error (an unknown
    /// `mode` included). Modes: `0` read, `1` write (create + truncate),
    /// `2` append (create). Never traps. **Effectful.** (ADR-0013.)
    RtOpen,
    /// `std::rt::close(take fd: Int) -> Int` — close `fd`; `0` on success,
    /// negative on host error. Never traps. **Effectful.** (ADR-0013.)
    RtClose,
    /// `std::rt::remove_file(in path: Str) -> Int` — remove the file at
    /// `path`; `0` on success, `-2` when it does not exist, another
    /// negative value on other host errors. Never traps. **Effectful.**
    /// (ADR-0013.)
    RtRemoveFile,
    /// `std::rt::listen(take port: Int) -> Int` — create an IPv4 TCP socket
    /// bound to `127.0.0.1:port` and listening (backlog 16, `SO_REUSEADDR`);
    /// returns the listening descriptor (`>= 0`) or a negative value on host
    /// error. Port `0` asks the host for an ephemeral port — pair with
    /// `bound_port`. Never traps. **Effectful.** (ADR-0014.)
    RtListen,
    /// `std::rt::bound_port(take fd: Int) -> Int` — the local port a
    /// listening descriptor is actually bound to (`getsockname`), or a
    /// negative value on host error. Never traps. **Effectful.**
    /// (ADR-0014.)
    RtBoundPort,
    /// `std::rt::accept(take fd: Int) -> Int` — accept one pending
    /// connection on a listening descriptor; returns the connected
    /// descriptor (`>= 0`) or a negative value on host error. Blocks until
    /// a connection arrives. Never traps. **Effectful.** (ADR-0014.)
    RtAccept,
    /// `std::rt::connect(in host: Str, take port: Int) -> Int` — open a TCP
    /// connection to `host:port` (`host` a numeric IPv4 address such as
    /// `"127.0.0.1"` — no name resolution); returns the connected
    /// descriptor (`>= 0`) or a negative value on host error. Never traps.
    /// **Effectful.** (ADR-0014.)
    RtConnect,
    /// `std::rt::accept_timeout(take fd: Int, take ms: Int) -> Int` — as
    /// [`Self::RtAccept`], but waits at most `ms` milliseconds. Returns the
    /// connected descriptor (`>= 0`), `-3` when the deadline passed with no
    /// pending connection, or `-1` on host error. A negative `ms` is a host
    /// error, never an unbounded wait. Never traps. **Effectful.**
    /// (ADR-0017.)
    RtAcceptTimeout,
    /// `std::rt::connect_timeout(in host: Str, take port: Int, take ms: Int)
    /// -> Int` — as [`Self::RtConnect`], but abandons the handshake after
    /// `ms` milliseconds. Returns the connected descriptor (`>= 0`), `-3` on
    /// timeout, or `-1` on host error. Never traps. **Effectful.**
    /// (ADR-0017.)
    RtConnectTimeout,
    /// `std::rt::read_byte_timeout(take fd: Int, take ms: Int) -> Int` — as
    /// [`Self::RtReadByte`], but waits at most `ms` milliseconds for
    /// readability. Returns the byte (`0..=255`), `-1` at end of input, `-2`
    /// on host error (both as `read_byte`), or `-3` on timeout. Never traps.
    /// **Effectful.** (ADR-0017.)
    RtReadByteTimeout,
    /// `std::rt::listen6(take port: Int) -> Int` — as [`Self::RtListen`],
    /// but creates an IPv6 TCP socket bound to `[::1]:port` (`IPV6_V6ONLY`,
    /// loopback only). Returns the listening descriptor (`>= 0`) or `-1` on
    /// host error. Never traps. **Effectful.** (ADR-0017.)
    RtListen6,
    /// `std::rt::peer_family(take fd: Int) -> Int` — the address family of a
    /// descriptor: `4` for IPv4, `6` for IPv6, or `-1` on host error. Never
    /// traps. **Effectful.** (ADR-0017.)
    RtPeerFamily,
    /// `std::rt::udp_bind(take port: Int) -> Int` — an IPv4 UDP socket bound
    /// to `0.0.0.0:port` (`INADDR_ANY`); the descriptor (`>= 0`) or `-1` on
    /// host error. Port `0` asks for an ephemeral port. Never traps.
    /// **Effectful.** (ADR-0017, amended 2026-09-08: the bind is
    /// `INADDR_ANY`, since a bind fixes the socket's *source* address and a
    /// loopback-bound datagram socket cannot send off-machine at all.
    /// `listen`/`listen6` still bind loopback — that is the inbound
    /// guarantee, and it is unchanged.)
    RtUdpBind,
    /// `std::rt::udp_send(take fd: Int, in host: Str, take port: Int,
    /// in bytes: Str) -> Int` — send one datagram; the byte count (`>= 0`)
    /// or `-1` on host error. Never traps. **Effectful.** (ADR-0017.)
    RtUdpSend,
    /// `std::rt::udp_recv(take fd: Int, take ms: Int) -> Int` — receive one
    /// datagram, waiting at most `ms` milliseconds, and stage it on the
    /// descriptor; its length (`>= 0`), `-3` on timeout, or `-1` on host
    /// error. Never traps. **Effectful.** (ADR-0017.)
    RtUdpRecv,
    /// `std::rt::udp_byte_at(take fd: Int, take i: Int) -> Int` — byte `i`
    /// of the datagram most recently staged on `fd` (`0..=255`), or `-1`
    /// when `i` is out of range or nothing is staged. Never traps.
    /// **Effectful.** (ADR-0017.)
    RtUdpByteAt,
    /// `std::rt::udp_peer_port(take fd: Int) -> Int` — the source port of
    /// the most recent `udp_recv` on `fd`, or `-1` if there was none. Never
    /// traps. **Effectful.** (ADR-0017.)
    RtUdpPeerPort,
    /// `std::rt::chan_new() -> Int` — create an unbounded FIFO channel of
    /// non-negative `Int` values; returns a channel handle (`>= 0`) or `-1`
    /// when the registry is exhausted. Handles are process-lived. Never
    /// traps. **Effectful.** (ADR-0015.)
    RtChanNew,
    /// `std::rt::chan_send(take ch: Int, take v: Int) -> Int` — enqueue
    /// `v`; `0` on success, `-1` on an invalid handle, a closed channel, or
    /// a negative `v` (refused so `chan_recv`'s `-1` stays unambiguous).
    /// Never traps. **Effectful.** (ADR-0015.)
    RtChanSend,
    /// `std::rt::chan_recv(take ch: Int) -> Int` — dequeue the oldest
    /// value, blocking until one is available; returns the value, or `-1`
    /// once the channel is closed and drained (or the handle is invalid).
    /// Never traps. **Effectful.** (ADR-0015.)
    RtChanRecv,
    /// `std::rt::chan_close(take ch: Int) -> Int` — close the channel:
    /// sends are refused and every blocked or future receive returns `-1`
    /// after the queue drains. `0` on success (idempotent), `-1` on an
    /// invalid handle. Never traps. **Effectful.** (ADR-0015.)
    RtChanClose,
    /// `std::rt::mutex_new() -> Int` — create a mutex; returns a handle
    /// (`>= 0`) or `-1` when the registry is exhausted. Handles are
    /// process-lived. Never traps. **Effectful.** (ADR-0015.)
    RtMutexNew,
    /// `std::rt::mutex_lock(take m: Int) -> Int` — acquire, blocking until
    /// available; `0` on success, `-1` on an invalid handle or a host error
    /// (a relock by the holding thread included — error-checking, never
    /// undefined behavior). Never traps. **Effectful.** (ADR-0015.)
    RtMutexLock,
    /// `std::rt::mutex_unlock(take m: Int) -> Int` — release; `0` on
    /// success, `-1` on an invalid handle or when the calling thread does
    /// not hold it. Never traps. **Effectful.** (ADR-0015.)
    RtMutexUnlock,
    /// `std::str::len(in s: Str) -> Int` — the byte length of `s`. Pure;
    /// never traps.
    StrLen,
    /// `std::str::byte_at(in s: Str, take index: Int) -> Int` — the byte
    /// (`0..=255`) at `index`; traps `IndexOutOfBounds` when `index < 0`
    /// or `index >= len(s)`. Pure.
    StrByteAt,
    /// `std::str::slice(in s: Str, take start: Int, take end: Int) -> Str`
    /// — the byte range `[start, end)`; traps `IndexOutOfBounds` unless
    /// `0 <= start <= end <= len(s)`. A byte-level operation: the range may
    /// split a multi-byte code point (the documented v0 contract). Pure.
    StrSlice,
    /// `std::string::empty() -> String` — the empty owned string. Pure;
    /// never traps. (ADR-0009.)
    StringEmpty,
    /// `std::string::from_str(in s: Str) -> String` — copy `s`'s bytes
    /// into a new owned buffer. Pure; never traps. (ADR-0009.)
    StringFromStr,
    /// `std::string::push_byte(mut s: String, take b: Int)` — append one
    /// byte to `s` in place; traps `InvalidByte` when `b < 0` or `b > 255`
    /// (the byte range is enforced, never silently masked). Pure.
    /// (ADR-0009.)
    StringPushByte,
    /// `std::string::append(mut s: String, in t: Str)` — append `t`'s
    /// bytes to `s` in place. Pure; never traps. (ADR-0009.)
    StringAppend,
    /// `std::string::concat(in a: Str, in b: Str) -> String` — a new owned
    /// buffer holding `a`'s bytes then `b`'s. Pure; never traps.
    /// (ADR-0009 — the operation ADR-0006's first amendment deferred here.)
    StringConcat,
    /// `std::string::len(in s: String) -> Int` — the byte length of `s`.
    /// Pure; never traps. (ADR-0009.)
    StringLen,
    /// `std::string::byte_at(in s: String, take i: Int) -> Int` — the byte
    /// (`0..=255`) at `i`; traps `IndexOutOfBounds` when `i < 0` or
    /// `i >= len(s)`. Pure. (ADR-0009.)
    StringByteAt,
    /// `std::string::slice(in s: String, take a: Int, take b: Int) ->
    /// String` — the byte range `[a, b)` copied out as a new owned
    /// `String` (no aliasing view — Q-0012 stays deferred); traps
    /// `IndexOutOfBounds` unless `0 <= a <= b <= len(s)`. Byte-level: the
    /// range may split a multi-byte code point. Pure. (ADR-0009.)
    StringSlice,
    /// `std::string::as_str(in s: String) -> Str` — a borrowed `Str` view of
    /// `s`'s bytes (the `{ptr, len}` prefix of the header), **no copy**. The
    /// returned `Str` is a **shared borrow** of `s`: it is valid only while
    /// `s` is (the ownership checker keeps `s` shared-borrowed for as long as
    /// the view is live, refusing a move/mutate/drop of `s` while it is —
    /// `O0001`/`O0002`/`O0005`, and `O0011` for a view escaping its frame).
    /// Pure; never traps. (ADR-0010 — resolves Q-0012.)
    StringAsStr,
    /// `std::array::empty() -> Array[Int]` — the empty growable array.
    /// Pure; never traps. (ADR-0009.)
    ArrayEmpty,
    /// `std::array::push(mut xs: Array[Int], take v: Int)` — append `v`
    /// to `xs` in place. Pure; never traps. (ADR-0009.)
    ArrayPush,
    /// `std::array::pop(mut xs: Array[Int]) -> Option[Int]` — remove and
    /// return the last element, or `None` when empty. Pure; never traps.
    /// (ADR-0009.)
    ArrayPop,
    /// `std::array::len(in xs: Array[Int]) -> Int` — the element count.
    /// Pure; never traps. (ADR-0009.)
    ArrayLen,
    /// `std::array::get(in xs: Array[Int], take i: Int) -> Int` — the
    /// element at `i`; traps `IndexOutOfBounds` when `i < 0` or
    /// `i >= len(xs)`. Pure. (ADR-0009.)
    ArrayGet,
    /// `std::array::set(mut xs: Array[T], take i: Int, take v: T)` —
    /// overwrite the element at `i` with `v` in place (the previous element
    /// is dropped); traps `IndexOutOfBounds` when `i < 0` or `i >= len(xs)`
    /// — `set` never grows the array. Pure. (ADR-0016.)
    ArraySet,
    /// `std::map::empty() -> Map[K, V]` — a new empty hash map. The key and
    /// value types are witnessed by context (an undetermined pair is
    /// `T0011`); the v0 surface supports `Map[Int, Int]` and
    /// `Map[Str, Int]`. Pure; never traps. (ADR-0011.)
    MapEmpty,
    /// `std::map::insert(mut m: Map[K, V], take k: K, take v: V) ->
    /// Option[V]` — insert/overwrite `k → v`, returning the **previous**
    /// value for `k` (`Some`) or `None` if `k` was absent. Pure; never
    /// traps. (ADR-0011.)
    MapInsert,
    /// `std::map::get(in m: Map[K, V], take k: K) -> Option[V]` — the value
    /// for `k`, or `None`. Pure; never traps. (ADR-0011.)
    MapGet,
    /// `std::map::contains_key(in m: Map[K, V], take k: K) -> Bool` — is
    /// `k` present? Pure; never traps. (ADR-0011.)
    MapContainsKey,
    /// `std::map::remove(mut m: Map[K, V], take k: K) -> Option[V]` —
    /// remove `k`, returning its value (`Some`) or `None`. The remaining
    /// entries keep their relative insertion order. Pure; never traps.
    /// (ADR-0011.)
    MapRemove,
    /// `std::map::len(in m: Map[K, V]) -> Int` — the entry count. Pure;
    /// never traps. (ADR-0011.)
    MapLen,
    /// `std::map::keys(in m: Map[K, V]) -> Array[K]` — a **new** array of
    /// the map's keys in **insertion order** (the deterministic order the
    /// ADR requires; `remove` preserves the relative order of the rest).
    /// Pure; never traps. (ADR-0011.)
    MapKeys,
    /// `std::float::sqrt(take x: Float) -> Float` — the IEEE 754 square
    /// root, correctly rounded (`sqrt(-1.0)` is NaN, `sqrt(-0.0)` is
    /// `-0.0`). Lowers to the hardware instruction; the interpreter computes
    /// the same correctly-rounded value, so every engine agrees bit for bit.
    /// Pure; never traps. (ADR-0029.)
    FloatSqrt,
    /// `std::array::filled(take n: Int, take value: T) -> Array[T]` — an
    /// array of `n` copies of `value`, made with one allocation of exactly
    /// the needed size (no growth from empty). `T` must be `Copy` (`O0010`,
    /// as for the repeat literal `[x; N]`). Pure. **Traps `IntegerOverflow`**
    /// on a negative `n` or one whose byte size overflows — an unsatisfiable
    /// length, the class an allocation failure already reports. (ADR-0030.)
    ArrayFilled,
    /// `std::boxed::new(take value: T) -> Box[T]` — move `value` into a fresh
    /// heap allocation the returned box uniquely owns. Pure (an allocation is
    /// not an observable effect, as for `String`/`Array`). (ADR-0028 Stage B.)
    BoxNew,
    /// `std::boxed::get(in b: Box[T]) -> T` — a copy of the boxed value: a
    /// plain copy for a `Copy` `T`, a deep copy for a heap-owning one, as
    /// `std::array::get` copies an element. Pure. (ADR-0028 Stage B.)
    BoxGet,
    /// `std::boxed::into(take b: Box[T]) -> T` — move the value out of the box
    /// and free the allocation. Pure. (ADR-0028 Stage B.)
    BoxInto,
    /// `std::int::wrapping_add(take a: T, take b: T) -> T` — `(a + b) mod
    /// 2^w` for any integer type `T` of width `w`, as a two's-complement bit
    /// pattern. Pure; **never traps** (`+` does). (ADR-0031.)
    IntWrappingAdd,
    /// `std::int::wrapping_sub(take a: T, take b: T) -> T` — `(a - b) mod
    /// 2^w`; `wrapping_sub(0, x)` is the wrapping negation. Pure; never
    /// traps. (ADR-0031.)
    IntWrappingSub,
    /// `std::int::wrapping_mul(take a: T, take b: T) -> T` — `(a * b) mod
    /// 2^w`. Pure; never traps. (ADR-0031.)
    IntWrappingMul,
    /// `std::int::rotate_left(take x: T, take n: N) -> T` — rotate `x`'s `w`
    /// bits left by `n` reduced Euclidean mod `w`, so a negative amount
    /// rotates the other way and `n + w` is the same rotation as `n`. The
    /// amount's integer type `N` is independent of `T`, as a shift's is.
    /// Pure; never traps (a shift by `w` does). (ADR-0031.)
    IntRotateLeft,
    /// `std::int::rotate_right(take x: T, take n: N) -> T` — as
    /// [`Self::IntRotateLeft`], rotating right. Pure; never traps.
    /// (ADR-0031.)
    IntRotateRight,
    /// `std::int::checked_add(take a: T, take b: T) -> Option[T]` — the sum
    /// when it fits `T`, `None` exactly where `+` would trap. Pure; never
    /// traps. (ADR-0031 Stage D.)
    IntCheckedAdd,
    /// `std::int::checked_sub(take a: T, take b: T) -> Option[T]` — as
    /// [`Self::IntCheckedAdd`], for `-`. Pure; never traps.
    IntCheckedSub,
    /// `std::int::checked_mul(take a: T, take b: T) -> Option[T]` — as
    /// [`Self::IntCheckedAdd`], for `*`. Pure; never traps.
    IntCheckedMul,
    /// `std::int::saturating_add(take a: T, take b: T) -> T` — the exact sum
    /// clamped to `[T::MIN, T::MAX]`. Pure; never traps. (ADR-0031 Stage E.)
    IntSaturatingAdd,
    /// `std::int::saturating_sub(take a: T, take b: T) -> T` — as
    /// [`Self::IntSaturatingAdd`], for `-` (an unsigned `a - b` with `b > a`
    /// is `0`). Pure; never traps.
    IntSaturatingSub,
    /// `std::int::saturating_mul(take a: T, take b: T) -> T` — as
    /// [`Self::IntSaturatingAdd`], for `*`. Pure; never traps.
    IntSaturatingMul,
}

/// How one builtin parameter receives its argument (the surface
/// `take`/`in`/`mut` mode of the fixed signature).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BuiltinParamMode {
    /// `take` — the callee owns the argument.
    Take,
    /// `in` — the argument is lent read-only for the call.
    In,
    /// `mut` — the argument is lent exclusively for the call and may be
    /// mutated through (the ADR-0009 in-place mutators). Requires a
    /// mutable place, exactly as any `mut` argument does (`O0004`).
    Mut,
}

impl BuiltinParamMode {
    /// The mode as it is written in a declaration: `take`, `in`, or `mut`.
    #[must_use]
    pub const fn keyword(self) -> &'static str {
        match self {
            Self::Take => "take",
            Self::In => "in",
            Self::Mut => "mut",
        }
    }
}

impl Builtin {
    /// Every builtin, in a fixed installation order.
    pub const ALL: [Self; 76] = [
        Self::RtWrite,
        Self::RtReadByte,
        Self::RtExit,
        Self::RtWriteString,
        Self::RtReadInto,
        Self::RtParMap,
        Self::RtParMapWith,
        Self::RtNowNanos,
        Self::RtRandomByte,
        Self::RtArgCount,
        Self::RtArgByte,
        Self::RtOpen,
        Self::RtClose,
        Self::RtRemoveFile,
        Self::RtListen,
        Self::RtBoundPort,
        Self::RtAccept,
        Self::RtConnect,
        Self::RtAcceptTimeout,
        Self::RtConnectTimeout,
        Self::RtReadByteTimeout,
        Self::RtListen6,
        Self::RtPeerFamily,
        Self::RtUdpBind,
        Self::RtUdpSend,
        Self::RtUdpRecv,
        Self::RtUdpByteAt,
        Self::RtUdpPeerPort,
        Self::RtChanNew,
        Self::RtChanSend,
        Self::RtChanRecv,
        Self::RtChanClose,
        Self::RtMutexNew,
        Self::RtMutexLock,
        Self::RtMutexUnlock,
        Self::StrLen,
        Self::StrByteAt,
        Self::StrSlice,
        Self::StringEmpty,
        Self::StringFromStr,
        Self::StringPushByte,
        Self::StringAppend,
        Self::StringConcat,
        Self::StringLen,
        Self::StringByteAt,
        Self::StringSlice,
        Self::StringAsStr,
        Self::ArrayEmpty,
        Self::ArrayPush,
        Self::ArrayPop,
        Self::ArrayLen,
        Self::ArrayGet,
        Self::ArraySet,
        Self::MapEmpty,
        Self::MapInsert,
        Self::MapGet,
        Self::MapContainsKey,
        Self::MapRemove,
        Self::MapLen,
        Self::MapKeys,
        Self::FloatSqrt,
        Self::ArrayFilled,
        Self::BoxNew,
        Self::BoxGet,
        Self::BoxInto,
        Self::IntWrappingAdd,
        Self::IntWrappingSub,
        Self::IntWrappingMul,
        Self::IntRotateLeft,
        Self::IntRotateRight,
        Self::IntCheckedAdd,
        Self::IntCheckedSub,
        Self::IntCheckedMul,
        Self::IntSaturatingAdd,
        Self::IntSaturatingSub,
        Self::IntSaturatingMul,
    ];

    /// The path of the module the builtin lives in.
    #[must_use]
    pub const fn module_path(self) -> &'static [&'static str] {
        match self {
            Self::RtWrite
            | Self::RtReadByte
            | Self::RtExit
            | Self::RtWriteString
            | Self::RtReadInto
            | Self::RtParMap
            | Self::RtParMapWith
            | Self::RtNowNanos
            | Self::RtRandomByte
            | Self::RtArgCount
            | Self::RtArgByte
            | Self::RtOpen
            | Self::RtClose
            | Self::RtRemoveFile
            | Self::RtListen
            | Self::RtBoundPort
            | Self::RtAccept
            | Self::RtConnect
            | Self::RtAcceptTimeout
            | Self::RtConnectTimeout
            | Self::RtReadByteTimeout
            | Self::RtListen6
            | Self::RtPeerFamily
            | Self::RtUdpBind
            | Self::RtUdpSend
            | Self::RtUdpRecv
            | Self::RtUdpByteAt
            | Self::RtUdpPeerPort
            | Self::RtChanNew
            | Self::RtChanSend
            | Self::RtChanRecv
            | Self::RtChanClose
            | Self::RtMutexNew
            | Self::RtMutexLock
            | Self::RtMutexUnlock => &["std", "rt"],
            Self::StrLen | Self::StrByteAt | Self::StrSlice => &["std", "str"],
            Self::StringEmpty
            | Self::StringFromStr
            | Self::StringPushByte
            | Self::StringAppend
            | Self::StringConcat
            | Self::StringLen
            | Self::StringByteAt
            | Self::StringSlice
            | Self::StringAsStr => &["std", "string"],
            Self::ArrayEmpty
            | Self::ArrayPush
            | Self::ArrayPop
            | Self::ArrayLen
            | Self::ArrayGet
            | Self::ArraySet
            | Self::ArrayFilled => &["std", "array"],
            Self::MapEmpty
            | Self::MapInsert
            | Self::MapGet
            | Self::MapContainsKey
            | Self::MapRemove
            | Self::MapLen
            | Self::MapKeys => &["std", "map"],
            Self::FloatSqrt => &["std", "float"],
            Self::BoxNew | Self::BoxGet | Self::BoxInto => &["std", "boxed"],
            Self::IntWrappingAdd
            | Self::IntWrappingSub
            | Self::IntWrappingMul
            | Self::IntRotateLeft
            | Self::IntRotateRight
            | Self::IntCheckedAdd
            | Self::IntCheckedSub
            | Self::IntCheckedMul
            | Self::IntSaturatingAdd
            | Self::IntSaturatingSub
            | Self::IntSaturatingMul => &["std", "int"],
        }
    }

    /// The builtin's unqualified name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::RtWrite => "write",
            Self::RtReadByte => "read_byte",
            Self::RtExit => "exit",
            Self::RtWriteString => "write_string",
            Self::RtReadInto => "read_into",
            Self::RtParMap => "par_map",
            Self::RtParMapWith => "par_map_with",
            Self::RtNowNanos => "now_nanos",
            Self::RtRandomByte => "random_byte",
            Self::RtArgCount => "arg_count",
            Self::RtArgByte => "arg_byte",
            Self::RtOpen => "open",
            Self::RtClose => "close",
            Self::RtRemoveFile => "remove_file",
            Self::RtListen => "listen",
            Self::RtBoundPort => "bound_port",
            Self::RtAccept => "accept",
            Self::RtConnect => "connect",
            Self::RtAcceptTimeout => "accept_timeout",
            Self::RtConnectTimeout => "connect_timeout",
            Self::RtReadByteTimeout => "read_byte_timeout",
            Self::RtListen6 => "listen6",
            Self::RtPeerFamily => "peer_family",
            Self::RtUdpBind => "udp_bind",
            Self::RtUdpSend => "udp_send",
            Self::RtUdpRecv => "udp_recv",
            Self::RtUdpByteAt => "udp_byte_at",
            Self::RtUdpPeerPort => "udp_peer_port",
            Self::RtChanNew => "chan_new",
            Self::RtChanSend => "chan_send",
            Self::RtChanRecv => "chan_recv",
            Self::RtChanClose => "chan_close",
            Self::RtMutexNew => "mutex_new",
            Self::RtMutexLock => "mutex_lock",
            Self::RtMutexUnlock => "mutex_unlock",
            Self::StrLen | Self::StringLen | Self::ArrayLen | Self::MapLen => "len",
            Self::StrByteAt | Self::StringByteAt => "byte_at",
            Self::StrSlice | Self::StringSlice => "slice",
            Self::StringEmpty | Self::ArrayEmpty | Self::MapEmpty => "empty",
            Self::StringFromStr => "from_str",
            Self::StringPushByte => "push_byte",
            Self::StringAppend => "append",
            Self::StringConcat => "concat",
            Self::StringAsStr => "as_str",
            Self::ArrayPush => "push",
            Self::ArrayPop => "pop",
            Self::ArraySet => "set",
            Self::ArrayGet | Self::MapGet => "get",
            Self::MapInsert => "insert",
            Self::MapContainsKey => "contains_key",
            Self::MapRemove => "remove",
            Self::MapKeys => "keys",
            Self::FloatSqrt => "sqrt",
            Self::ArrayFilled => "filled",
            Self::BoxNew => "new",
            Self::BoxGet => "get",
            Self::BoxInto => "into",
            Self::IntWrappingAdd => "wrapping_add",
            Self::IntWrappingSub => "wrapping_sub",
            Self::IntWrappingMul => "wrapping_mul",
            Self::IntRotateLeft => "rotate_left",
            Self::IntRotateRight => "rotate_right",
            Self::IntCheckedAdd => "checked_add",
            Self::IntCheckedSub => "checked_sub",
            Self::IntCheckedMul => "checked_mul",
            Self::IntSaturatingAdd => "saturating_add",
            Self::IntSaturatingSub => "saturating_sub",
            Self::IntSaturatingMul => "saturating_mul",
        }
    }

    /// The fully qualified path, for diagnostics (`std::rt::write`).
    #[must_use]
    pub const fn qualified_name(self) -> &'static str {
        match self {
            Self::RtWrite => "std::rt::write",
            Self::RtReadByte => "std::rt::read_byte",
            Self::RtExit => "std::rt::exit",
            Self::RtWriteString => "std::rt::write_string",
            Self::RtReadInto => "std::rt::read_into",
            Self::RtParMap => "std::rt::par_map",
            Self::RtParMapWith => "std::rt::par_map_with",
            Self::RtNowNanos => "std::rt::now_nanos",
            Self::RtRandomByte => "std::rt::random_byte",
            Self::RtArgCount => "std::rt::arg_count",
            Self::RtArgByte => "std::rt::arg_byte",
            Self::RtOpen => "std::rt::open",
            Self::RtClose => "std::rt::close",
            Self::RtRemoveFile => "std::rt::remove_file",
            Self::RtListen => "std::rt::listen",
            Self::RtBoundPort => "std::rt::bound_port",
            Self::RtAccept => "std::rt::accept",
            Self::RtConnect => "std::rt::connect",
            Self::RtAcceptTimeout => "std::rt::accept_timeout",
            Self::RtConnectTimeout => "std::rt::connect_timeout",
            Self::RtReadByteTimeout => "std::rt::read_byte_timeout",
            Self::RtListen6 => "std::rt::listen6",
            Self::RtPeerFamily => "std::rt::peer_family",
            Self::RtUdpBind => "std::rt::udp_bind",
            Self::RtUdpSend => "std::rt::udp_send",
            Self::RtUdpRecv => "std::rt::udp_recv",
            Self::RtUdpByteAt => "std::rt::udp_byte_at",
            Self::RtUdpPeerPort => "std::rt::udp_peer_port",
            Self::RtChanNew => "std::rt::chan_new",
            Self::RtChanSend => "std::rt::chan_send",
            Self::RtChanRecv => "std::rt::chan_recv",
            Self::RtChanClose => "std::rt::chan_close",
            Self::RtMutexNew => "std::rt::mutex_new",
            Self::RtMutexLock => "std::rt::mutex_lock",
            Self::RtMutexUnlock => "std::rt::mutex_unlock",
            Self::StrLen => "std::str::len",
            Self::StrByteAt => "std::str::byte_at",
            Self::StrSlice => "std::str::slice",
            Self::StringEmpty => "std::string::empty",
            Self::StringFromStr => "std::string::from_str",
            Self::StringPushByte => "std::string::push_byte",
            Self::StringAppend => "std::string::append",
            Self::StringConcat => "std::string::concat",
            Self::StringLen => "std::string::len",
            Self::StringByteAt => "std::string::byte_at",
            Self::StringSlice => "std::string::slice",
            Self::StringAsStr => "std::string::as_str",
            Self::ArrayEmpty => "std::array::empty",
            Self::ArrayPush => "std::array::push",
            Self::ArrayPop => "std::array::pop",
            Self::ArrayLen => "std::array::len",
            Self::ArrayGet => "std::array::get",
            Self::ArraySet => "std::array::set",
            Self::MapEmpty => "std::map::empty",
            Self::MapInsert => "std::map::insert",
            Self::MapGet => "std::map::get",
            Self::MapContainsKey => "std::map::contains_key",
            Self::MapRemove => "std::map::remove",
            Self::MapLen => "std::map::len",
            Self::MapKeys => "std::map::keys",
            Self::FloatSqrt => "std::float::sqrt",
            Self::ArrayFilled => "std::array::filled",
            Self::BoxNew => "std::boxed::new",
            Self::BoxGet => "std::boxed::get",
            Self::BoxInto => "std::boxed::into",
            Self::IntWrappingAdd => "std::int::wrapping_add",
            Self::IntWrappingSub => "std::int::wrapping_sub",
            Self::IntWrappingMul => "std::int::wrapping_mul",
            Self::IntRotateLeft => "std::int::rotate_left",
            Self::IntRotateRight => "std::int::rotate_right",
            Self::IntCheckedAdd => "std::int::checked_add",
            Self::IntCheckedSub => "std::int::checked_sub",
            Self::IntCheckedMul => "std::int::checked_mul",
            Self::IntSaturatingAdd => "std::int::saturating_add",
            Self::IntSaturatingSub => "std::int::saturating_sub",
            Self::IntSaturatingMul => "std::int::saturating_mul",
        }
    }

    /// Is this builtin **effectful** (a `std::rt` host effect, ADR-0006)?
    /// The `std::str` builtins and the ADR-0009 allocator-core builtins
    /// (`std::string`/`std::array`) are pure computation — allocation is
    /// deterministic, not I/O — so specs may reach them freely.
    #[must_use]
    pub const fn is_effect(self) -> bool {
        matches!(
            self,
            Self::RtWrite
                | Self::RtReadByte
                | Self::RtExit
                | Self::RtWriteString
                | Self::RtReadInto
                | Self::RtParMap
                | Self::RtParMapWith
                | Self::RtNowNanos
                | Self::RtRandomByte
                | Self::RtArgCount
                | Self::RtArgByte
                | Self::RtOpen
                | Self::RtClose
                | Self::RtRemoveFile
                | Self::RtListen
                | Self::RtBoundPort
                | Self::RtAccept
                | Self::RtConnect
                | Self::RtAcceptTimeout
                | Self::RtConnectTimeout
                | Self::RtReadByteTimeout
                | Self::RtListen6
                | Self::RtPeerFamily
                | Self::RtUdpBind
                | Self::RtUdpSend
                | Self::RtUdpRecv
                | Self::RtUdpByteAt
                | Self::RtUdpPeerPort
                | Self::RtChanNew
                | Self::RtChanSend
                | Self::RtChanRecv
                | Self::RtChanClose
                | Self::RtMutexNew
                | Self::RtMutexLock
                | Self::RtMutexUnlock
        )
    }

    /// How a caller writes the builtin: each parameter's name and type
    /// spelling, and the return type's — `T` an array element or box pointee
    /// (or, in `std::int`, any integer type), `K`/`V` a map's key and value,
    /// `N` a rotation amount's integer type. `None` for the `std::rt` primitives,
    /// which programs reach through the library's `std::io`/`std::fs`/... .
    ///
    /// The checker's own signatures ([`Self::param_modes`] aside) are
    /// `Int`-seeded and made generic by dedicated checking code, so they would
    /// tell a caller that `push` takes only an `Array[Int]`. This is the shape
    /// to show instead; `tuo-cli/tests/cheatsheet_command.rs` compiles a call
    /// through every one, so a spelling that drifts from the checker fails.
    #[must_use]
    pub const fn surface(self) -> Option<(&'static [(&'static str, &'static str)], &'static str)> {
        let shape: (&[(&str, &str)], &str) = match self {
            Self::StrLen => (&[("s", "Str")], "Int"),
            Self::StrByteAt => (&[("s", "Str"), ("index", "Int")], "Int"),
            Self::StrSlice => (&[("s", "Str"), ("start", "Int"), ("end", "Int")], "Str"),
            Self::StringEmpty => (&[], "String"),
            Self::StringFromStr => (&[("s", "Str")], "String"),
            Self::StringPushByte => (&[("s", "String"), ("byte", "Int")], "()"),
            Self::StringAppend => (&[("s", "String"), ("piece", "Str")], "()"),
            Self::StringConcat => (&[("a", "Str"), ("b", "Str")], "String"),
            Self::StringLen => (&[("s", "String")], "Int"),
            Self::StringByteAt => (&[("s", "String"), ("index", "Int")], "Int"),
            Self::StringSlice => (
                &[("s", "String"), ("start", "Int"), ("end", "Int")],
                "String",
            ),
            Self::StringAsStr => (&[("s", "String")], "Str"),
            Self::ArrayEmpty => (&[], "Array[T]"),
            Self::ArrayFilled => (&[("n", "Int"), ("value", "T")], "Array[T]"),
            Self::ArrayPush => (&[("xs", "Array[T]"), ("value", "T")], "()"),
            Self::ArrayPop => (&[("xs", "Array[T]")], "Option[T]"),
            Self::ArrayLen => (&[("xs", "Array[T]")], "Int"),
            Self::ArrayGet => (&[("xs", "Array[T]"), ("index", "Int")], "T"),
            Self::ArraySet => (
                &[("xs", "Array[T]"), ("index", "Int"), ("value", "T")],
                "()",
            ),
            Self::MapEmpty => (&[], "Map[K, V]"),
            Self::MapInsert => (
                &[("m", "Map[K, V]"), ("key", "K"), ("value", "V")],
                "Option[V]",
            ),
            Self::MapGet => (&[("m", "Map[K, V]"), ("key", "K")], "Option[V]"),
            Self::MapContainsKey => (&[("m", "Map[K, V]"), ("key", "K")], "Bool"),
            Self::MapRemove => (&[("m", "Map[K, V]"), ("key", "K")], "Option[V]"),
            Self::MapLen => (&[("m", "Map[K, V]")], "Int"),
            Self::MapKeys => (&[("m", "Map[K, V]")], "Array[K]"),
            Self::FloatSqrt => (&[("x", "Float")], "Float"),
            Self::BoxNew => (&[("value", "T")], "Box[T]"),
            Self::BoxGet | Self::BoxInto => (&[("b", "Box[T]")], "T"),
            Self::IntWrappingAdd
            | Self::IntWrappingSub
            | Self::IntWrappingMul
            | Self::IntSaturatingAdd
            | Self::IntSaturatingSub
            | Self::IntSaturatingMul => (&[("a", "T"), ("b", "T")], "T"),
            Self::IntRotateLeft | Self::IntRotateRight => (&[("x", "T"), ("n", "N")], "T"),
            Self::IntCheckedAdd | Self::IntCheckedSub | Self::IntCheckedMul => {
                (&[("a", "T"), ("b", "T")], "Option[T]")
            }
            _ => return None,
        };
        Some(shape)
    }

    /// The builtin as a caller-facing declaration, modes included —
    /// `fn push(mut xs: Array[T], take value: T) -> ()` — or `None` for the
    /// `std::rt` primitives (see [`Self::surface`]).
    #[must_use]
    pub fn declaration(self) -> Option<String> {
        let (params, ret) = self.surface()?;
        let rendered: Vec<String> = params
            .iter()
            .zip(self.param_modes())
            .map(|((name, ty), mode)| format!("{} {name}: {ty}", mode.keyword()))
            .collect();
        Some(format!(
            "fn {}({}) -> {ret}",
            self.name(),
            rendered.join(", ")
        ))
    }

    /// The declared parameter modes, in declaration order.
    #[must_use]
    pub const fn param_modes(self) -> &'static [BuiltinParamMode] {
        use BuiltinParamMode::{In, Mut, Take};
        match self {
            Self::RtWrite => &[Take, In],
            Self::RtReadByte | Self::RtExit => &[Take],
            Self::RtWriteString => &[Take, In],
            Self::RtReadInto => &[Take, Mut, Take],
            Self::RtParMap => &[Take, In, Take],
            Self::RtParMapWith => &[Take, In, In, Take],
            Self::RtNowNanos | Self::RtArgCount | Self::RtRandomByte => &[],
            Self::RtArgByte => &[Take, Take],
            Self::RtOpen => &[In, Take],
            Self::RtClose => &[Take],
            Self::RtRemoveFile => &[In],
            Self::RtListen
            | Self::RtBoundPort
            | Self::RtAccept
            | Self::RtListen6
            | Self::RtPeerFamily
            | Self::RtUdpBind
            | Self::RtUdpPeerPort => &[Take],
            Self::RtUdpSend => &[Take, In, Take, In],
            Self::RtUdpRecv | Self::RtUdpByteAt => &[Take, Take],
            Self::RtConnect => &[In, Take],
            Self::RtAcceptTimeout | Self::RtReadByteTimeout => &[Take, Take],
            Self::RtConnectTimeout => &[In, Take, Take],
            Self::RtChanNew | Self::RtMutexNew => &[],
            Self::RtChanSend => &[Take, Take],
            Self::RtChanRecv | Self::RtChanClose | Self::RtMutexLock | Self::RtMutexUnlock => {
                &[Take]
            }
            Self::StrLen => &[In],
            Self::StrByteAt => &[In, Take],
            Self::StrSlice => &[In, Take, Take],
            Self::StringEmpty | Self::ArrayEmpty => &[],
            Self::StringFromStr => &[In],
            Self::StringPushByte => &[Mut, Take],
            Self::StringAppend => &[Mut, In],
            Self::StringConcat => &[In, In],
            Self::StringLen | Self::ArrayLen | Self::StringAsStr => &[In],
            Self::StringByteAt | Self::ArrayGet => &[In, Take],
            Self::StringSlice => &[In, Take, Take],
            Self::ArrayPush => &[Mut, Take],
            Self::ArrayPop => &[Mut],
            Self::ArraySet => &[Mut, Take, Take],
            Self::MapEmpty => &[],
            Self::MapInsert => &[Mut, Take, Take],
            Self::MapGet | Self::MapContainsKey => &[In, Take],
            Self::MapRemove => &[Mut, Take],
            Self::MapLen | Self::MapKeys => &[In],
            Self::FloatSqrt => &[Take],
            Self::ArrayFilled => &[Take, Take],
            Self::BoxNew | Self::BoxInto => &[Take],
            Self::BoxGet => &[In],
            Self::IntWrappingAdd
            | Self::IntWrappingSub
            | Self::IntWrappingMul
            | Self::IntRotateLeft
            | Self::IntRotateRight
            | Self::IntCheckedAdd
            | Self::IntCheckedSub
            | Self::IntCheckedMul
            | Self::IntSaturatingAdd
            | Self::IntSaturatingSub
            | Self::IntSaturatingMul => &[Take, Take],
        }
    }
}
