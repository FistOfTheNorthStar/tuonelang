//! The tuonelang runtime ABI: how values are laid out in memory.
//!
//! This module is the single normative implementation of
//! [`specification/abi.md`](../../../specification/abi.md). It computes the
//! **backend-independent** in-memory layout of every tuonelang type — its size,
//! alignment, and (for aggregates) field offsets and enum discriminant
//! numbering — from `tuo-types` alone. No Cranelift or LLVM type
//! appears here; a backend *consults* these layouts, it never defines its own,
//! so the two backends and the interpreter cannot drift into incompatible
//! memory models.
//!
//! # Version
//!
//! The ABI is not yet frozen, so it carries an explicit integer
//! [`ABI_VERSION`], bumped on any layout-affecting change — exactly as the
//! machine protocol and diagnostics schema are versioned. Versioning before
//! stability lets tests assert "this is ABI v0" and lets a future artifact
//! detect a mismatch rather than silently reinterpret bytes.
//!
//! # Scope (v0)
//!
//! Layouts are computed for the concrete, non-generic value types. A function
//! value (`Fn`, ADR-0008 Tier 1) is a single code pointer. Types that carry no
//! runtime value (`Never`, `Range`), that still need generic substitution, or
//! that are compiler-internal placeholders (`Var`, `Param`, `Error`) yield a
//! [`LayoutError`] rather than a guessed layout — the caller reports
//! "unsupported", mirroring the backend's own refusal to lower them.

use tuo_types::{FloatKind, IntKind, Ty, TypeckResult, WrapperKind};

/// The version of the runtime ABI these layouts implement.
///
/// `5` — unstable. Any change to a layout, offset, discriminant numbering,
/// calling-convention rule, or runtime-symbol meaning **must** increment this
/// in the same commit that updates the tests pinning the affected layout.
/// Additive, non-layout-affecting clarifications do not bump it.
///
/// `1` corrects `Option`'s variant numbering to match the interpreter and MIR
/// (`Some` = variant 0 with the payload, `None` = variant 1, empty). The prior
/// `0` had `Option` reversed, which no backend exercised until ADR-0004 Stage 1
/// aggregate lowering read its payload offset.
///
/// `2` — adds the inline `[T; N]` fixed-size array layout
/// (`size = N × stride(T)`, `align = align(T)`, element `i` at
/// `i × stride(T)`); no existing layout changed. (ADR-0004 Stage 2.)
///
/// `3` — adds the effect runtime symbols (`tuo_rt_write`, `tuo_rt_read_byte`,
/// `tuo_rt_exit`; see [`crate::effect`]); no layout changed. (ADR-0006
/// Stage B.)
///
/// `4` — the allocation seam is now linked and used (ADR-0009 Stage B): the
/// `tuo_rt_alloc`/`tuo_rt_dealloc` symbols (see [`crate::alloc`]) went from
/// specified-but-unlinked to load-bearing — the backends lower the
/// `String`/`Array[Int]` heap operations through them and the CLI links the
/// allocator C source into every built binary. No layout changed; the
/// bump reflects the runtime-symbol meaning going from unused to load-bearing.
///
/// `5` — the function type (`Ty::Fn`) gains a layout (ADR-0008 Tier 1): a
/// single code pointer (pointer-width, `Copy`), where it previously had none
/// (`layout_of` returned a [`LayoutError`]). A previously unlayoutable type
/// gaining a layout is a layout-affecting change, so the version bumps.
///
/// `6` — the map type (`Ty::Map`, ADR-0011) gains a layout: the three-word
/// `{ptr, len, cap}` header over the dense entries buffer, plus the
/// `tuo_rt_map_*` runtime symbols (see [`crate::map`]) that own every table
/// internal (the hash index never appears in the header). A new heap layout
/// is layout-affecting, so the version bumps.
///
/// `7` — adds the OS-boundary effect symbols (ADR-0013: `tuo_rt_now_nanos`,
/// `tuo_rt_arg_count`, `tuo_rt_arg_byte`, `tuo_rt_open`, `tuo_rt_close`,
/// `tuo_rt_remove_file`; see [`crate::effect`]), and the runtime now captures
/// `argc`/`argv` before `main` via a platform initializer. No layout changed;
/// the bump reflects the new load-bearing runtime symbols, exactly as `3` did.
///
/// `8` — adds the socket effect symbols (ADR-0014: `tuo_rt_listen`,
/// `tuo_rt_bound_port`, `tuo_rt_accept`, `tuo_rt_connect`; see
/// [`crate::effect`]) — descriptor producers on the existing seam, released
/// by the existing `tuo_rt_close`. No layout changed; the bump reflects the
/// new load-bearing runtime symbols.
///
/// `9` — adds the channel and mutex effect symbols (ADR-0015:
/// `tuo_rt_chan_new`/`send`/`recv`/`close`,
/// `tuo_rt_mutex_new`/`lock`/`unlock`; see [`crate::effect`]) — runtime-owned
/// synchronization objects behind opaque `Int` handles. No layout changed;
/// the bump reflects the new load-bearing runtime symbols.
///
/// `13` — the map's **entry stride becomes value-dependent** (ADR-0023 Stage
/// B2). An entry was `{key, i64 value}` at one of two fixed strides; it is now
/// `{key, value}` at `key_size + value_stride`, where the value stride is a
/// **caller-supplied** argument. Every `tuo_rt_map_*` signature changed: the
/// value crosses **by pointer** (`const void *v`) rather than by value, and
/// each entry point takes an `unsigned long long vs`. This admits the borrowed
/// `Str` value (a two-word view, [`crate::map::STR_VALUE_STRIDE`]) alongside
/// the word-sized `Copy` scalars. A changed entry layout *and* a changed
/// runtime-symbol signature are both layout-affecting, so the version bumps.
///
/// `14` — `Box[T]` values lower (ADR-0028 Stage B): a box is passed as a
/// pointer-width scalar, and its pointee's drop/deep-copy glue is an
/// out-of-line function per pointee type. The `Box` *layout* is the one this
/// document already specified; what changed is that code now relies on it.
/// The runtime also gains the stack-overflow trap ([`crate::TrapCode`]
/// `StackOverflow`, code `6`) and the `tuo_rt_thread_guard`/`unguard`
/// symbols every runtime thread arms it with, and `par_map` workers get an
/// 8 MiB stack.
///
/// `15` — `Option[Box[T]]` is **niche-packed**: a box is never null, so
/// `None` is the null pointer and `Some(b)` is `b` itself, one pointer word
/// with no discriminant ([`tag_repr`] → [`TagRepr::NullPointer`]). It was a
/// `u32` tag plus a padded pointer, 16 bytes, which doubled the size of every
/// node of a boxed tree (`binary-trees`'s `Node` went from 32 bytes to 16).
/// The variant *numbering* is unchanged (`Some` = 0, `None` = 1), so the
/// interpreter's `Value::Variant` still agrees; only where it is stored moved.
///
/// `16` — the map admits an **owned `String` value** (ADR-0023 Stage B2.2):
/// its value slot is the 24-byte `{ptr, len, cap}` header
/// ([`crate::map::STRING_VALUE_STRIDE`]), so the compiler's `{found, value}`
/// out buffer widens to **four words** (the found flag plus the widest value
/// stride), and `tuo_rt_map_drop` changes shape from `(hdr, stride)` to
/// `(hdr, key_size, vs, drop_value)`: it calls the `drop_value` callback on
/// every live entry's value slot before freeing the block, and is passed null
/// for a value that owns nothing. A new value stride and a changed runtime
/// symbol signature are both layout-affecting, so the version bumps.
///
/// `17` — adds the bulk-read effect symbol `tuo_rt_read_into` (ADR-0052). No
/// layout changes, but the runtime now grows a `String`'s buffer itself, so
/// its header and allocation size are a contract with the shim and not only
/// between the two backends.
///
/// `18` — replaces `tuo_rt_par_map` with `tuo_rt_par_for` (ADR-0034 D2), which
/// runs a backend-generated body per task and knows no element type.
///
/// `19` — the small-block pool (ADR-0055) makes the `size` and `align` passed
/// to `tuo_rt_dealloc` load-bearing, where they were informational, and adds
/// `tuo_rt_alloc_thread_exit`, which every runtime thread calls last. No
/// layout changed.
pub const ABI_VERSION: u32 = 19;

/// The pointer width, in bytes, of the ABI's supported hosts.
///
/// v0 targets 64-bit development hosts, so a pointer — and `Isize`/`Usize` — is
/// 8 bytes. This is the width the interpreter models `Isize`/`Usize` at, so
/// results agree. A future 32-bit target would bump [`ABI_VERSION`].
pub const POINTER_SIZE: u64 = 8;

/// The alignment, in bytes, of a pointer — equal to [`POINTER_SIZE`].
pub const POINTER_ALIGN: u64 = 8;

/// The size and alignment of a value in memory, in bytes.
///
/// `align` is always a power of two; `size` is always a multiple of `align`
/// (values are padded to their alignment, the `#[repr(C)]` rule), so an array
/// of the value tiles with no gaps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout {
    /// The size in bytes, including tail padding to a multiple of `align`.
    pub size: u64,
    /// The alignment in bytes; a power of two, at least 1.
    pub align: u64,
}

impl Layout {
    /// A zero-sized value with alignment 1 (the layout of `Unit`).
    pub const ZERO: Self = Self { size: 0, align: 1 };

    /// A scalar layout of `size` bytes, self-aligned (`align == size`), for a
    /// power-of-two `size`. This is the shape of every primitive.
    #[must_use]
    pub const fn scalar(size: u64) -> Self {
        Self { size, align: size }
    }

    /// A single machine pointer.
    #[must_use]
    pub const fn pointer() -> Self {
        Self {
            size: POINTER_SIZE,
            align: POINTER_ALIGN,
        }
    }

    /// `n` pointer-width words, pointer-aligned — the shape of the `String`,
    /// `Array`, `Str`, and slice headers.
    #[must_use]
    pub const fn words(n: u64) -> Self {
        Self {
            size: POINTER_SIZE * n,
            align: POINTER_ALIGN,
        }
    }

    /// The stride of this layout in an array: `size` already includes tail
    /// padding, so element *i* sits at `i * stride`.
    #[must_use]
    pub const fn stride(self) -> u64 {
        self.size
    }
}

/// Why a type has no v0 runtime layout.
///
/// These are the exact cases the backend also refuses: types that carry no
/// value, that still need generic substitution, or that are compiler-internal
/// placeholders. The caller turns this into an "unsupported" codegen error.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LayoutError {
    /// A human-readable reason, naming the offending type.
    pub message: String,
}

impl LayoutError {
    fn new(reason: impl Into<String>) -> Self {
        Self {
            message: reason.into(),
        }
    }
}

impl std::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LayoutError {}

/// Round `offset` up to the next multiple of `align` (a power of two).
#[must_use]
pub const fn align_up(offset: u64, align: u64) -> u64 {
    // `align` is a power of two, so this is the standard bit-twiddle.
    offset.wrapping_add(align - 1) & !(align - 1)
}

/// The exact byte width of an integer kind. `Isize`/`Usize` are pointer-width
/// ([`POINTER_SIZE`]), matching the interpreter's 64-bit model on these hosts.
#[must_use]
pub const fn int_size(kind: IntKind) -> u64 {
    match kind {
        IntKind::I8 | IntKind::U8 => 1,
        IntKind::I16 | IntKind::U16 => 2,
        IntKind::I32 | IntKind::U32 => 4,
        IntKind::I64 | IntKind::U64 => 8,
        IntKind::Isize | IntKind::Usize => POINTER_SIZE,
    }
}

/// The byte width of a floating-point kind.
#[must_use]
pub const fn float_size(kind: FloatKind) -> u64 {
    match kind {
        FloatKind::F32 => 4,
        FloatKind::F64 => 8,
    }
}

/// The discriminant type of every enum-like type: an unsigned 32-bit tag whose
/// value is the variant's declaration-order index — byte-identical to the
/// interpreter's `Value::Variant { variant, .. }`.
pub const DISCRIMINANT_SIZE: u64 = 4;
/// The alignment of the [`DISCRIMINANT_SIZE`] tag.
pub const DISCRIMINANT_ALIGN: u64 = 4;

/// How an enum-shaped value records which variant is live.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TagRepr {
    /// A [`DISCRIMINANT_SIZE`] `u32` tag at offset 0 holding the variant's
    /// declaration-order index; the payload follows it.
    Tag,
    /// No tag: the value is one pointer word that is null exactly when
    /// `null_variant` is live, and is otherwise the payload of the one other
    /// variant, at offset 0. Only `Option[Box[T]]` is laid out this way, since
    /// a `Box` is never null (ABI 15).
    NullPointer {
        /// The variant the null pointer stands for (`None`, variant 1).
        null_variant: u32,
    },
}

/// How `ty`, an enum-shaped type, records its live variant. A backend must
/// consult this wherever it reads or writes a discriminant, and only there.
#[must_use]
pub fn tag_repr(ty: &Ty) -> TagRepr {
    match ty {
        Ty::Option(inner) if matches!(**inner, Ty::Wrapper(WrapperKind::Box, _)) => {
            TagRepr::NullPointer { null_variant: 1 }
        }
        _ => TagRepr::Tag,
    }
}

/// The layout of a tuonelang type, per [`specification/abi.md`].
///
/// `types` resolves user structs and enums to their fields; it may be a
/// [`TypeckResult::default`] for a program that uses no user aggregates. A type
/// with no v0 layout (see [module docs](self)) yields [`LayoutError`].
///
/// # Errors
///
/// Returns [`LayoutError`] for a type that carries no runtime value, still
/// needs generic substitution, or is a compiler-internal placeholder.
pub fn layout_of(ty: &Ty, types: &TypeckResult) -> Result<Layout, LayoutError> {
    match ty {
        Ty::Unit => Ok(Layout::ZERO),
        Ty::Bool => Ok(Layout::scalar(1)),
        Ty::Char => Ok(Layout::scalar(4)),
        Ty::Int(kind) => Ok(Layout::scalar(int_size(*kind))),
        Ty::Float(kind) => Ok(Layout::scalar(float_size(*kind))),

        // Owned/borrowed headers, all pointer-word tuples.
        Ty::String => Ok(Layout::words(3)),   // (ptr, len, cap)
        Ty::Str => Ok(Layout::words(2)),      // (ptr, len)
        Ty::Array(_) => Ok(Layout::words(3)), // (ptr, len, cap)
        // The map header (ADR-0011): the same three-word `{ptr, len, cap}`
        // shape — `ptr` → the dense entries buffer (insertion order), `len` =
        // live entry count, `cap` = entry capacity. The hash *index* is an
        // internal allocation owned entirely by the `tuo_rt_map_*` shim (see
        // `crate::map`); it never appears in the header, so its layout is not
        // part of the ABI a backend consults.
        Ty::Map(..) => Ok(Layout::words(3)), // (ptr, len, cap)

        // Memory wrappers: a single (non-null) pointer each.
        Ty::Wrapper(WrapperKind::Box | WrapperKind::Shared | WrapperKind::Weak, _) => {
            Ok(Layout::pointer())
        }

        // A function value (ADR-0008 Tier 1): a single code pointer,
        // pointer-width and `Copy` — the same one-word layout regardless of
        // the signature (the modes and parameter types are a compile-time
        // concern, not part of the runtime representation).
        Ty::Fn(_) => Ok(Layout::pointer()),

        Ty::Tuple(fields) => aggregate_layout(fields.iter().cloned(), types),

        // The inline fixed-size array `[T; N]` (ADR-0004 Stage 2): no
        // header, no indirection, no allocation — the value *is* its `N`
        // elements. Element `i` lives at byte offset `i * stride(T)`;
        // `Layout::stride` (size includes tail padding, so elements tile
        // with no gaps) is the whole story — no per-element offsets table
        // is needed. `[T; 0]` is a ZST that still aligns like `T`. Element
        // layout errors propagate, so `[Never; 2]` etc. are refused
        // exactly as their element is. NOTE: this arm belongs with the
        // aggregates — the `Ty::Array` *header* arm above is untouched.
        Ty::FixedArray(elem, n) => {
            let e = layout_of(elem, types)?;
            let size = n
                .checked_mul(e.stride())
                .ok_or_else(|| LayoutError::new("fixed array size overflows"))?;
            Ok(Layout {
                size,
                align: e.align,
            })
        }

        Ty::Struct(symbol, args) => {
            let shape = types
                .struct_shape(*symbol)
                .ok_or_else(|| LayoutError::new("layout of an unknown struct"))?;
            require_monomorphic(&shape.type_params, args, "struct")?;
            aggregate_layout(shape.fields.iter().map(|(_, ty)| ty.clone()), types)
        }

        Ty::Enum(symbol, args) => {
            let shape = types
                .enum_shape(*symbol)
                .ok_or_else(|| LayoutError::new("layout of an unknown enum"))?;
            require_monomorphic(&shape.type_params, args, "enum")?;
            let variants = shape
                .variants
                .iter()
                .map(|(_, fields)| fields.iter().map(|(_, ty)| ty.clone()).collect::<Vec<_>>());
            enum_layout(variants, types)
        }

        // `Option`/`Result` are the two canonical two-variant enums; they lay
        // out exactly as user enums do, in declaration order. The interpreter and
        // MIR number `Some`/`Ok` = variant 0 and `None`/`Err` = variant 1, so the
        // ABI must too (byte-identical to `Value::Variant`): `Some` carries the
        // payload at variant 0, `None` is the empty variant 1.
        // ... except that `Option[Box[T]]` is the box's own pointer, null for
        // `None` (ABI 15, [`tag_repr`]).
        Ty::Option(_) if tag_repr(ty) != TagRepr::Tag => Ok(Layout::pointer()),
        Ty::Option(inner) => enum_layout([vec![(**inner).clone()], Vec::new()], types),
        Ty::Result(ok, err) => enum_layout([vec![(**ok).clone()], vec![(**err).clone()]], types),

        // No runtime value / needs substitution / internal placeholder.
        Ty::Never => Err(LayoutError::new("`Never` has no runtime layout")),
        Ty::Range(_) => Err(LayoutError::new(
            "`Range` is iteration-internal and has no v0 value layout",
        )),
        Ty::Param(_) => Err(LayoutError::new(
            "a generic parameter has no layout until monomorphized",
        )),
        Ty::Var(_) => Err(LayoutError::new("an inference variable has no layout")),
        Ty::Error => Err(LayoutError::new("the error type has no layout")),
    }
}

/// v0 lays out only fully-concrete aggregates. A struct/enum that declares
/// generic parameters (whether or not `args` supplies them) needs
/// substitution, which is deferred; refuse it with a clear message.
fn require_monomorphic(
    type_params: &[impl Sized],
    args: &[Ty],
    what: &str,
) -> Result<(), LayoutError> {
    if type_params.is_empty() && args.is_empty() {
        Ok(())
    } else {
        Err(LayoutError::new(format!(
            "generic {what} layout needs monomorphization, deferred in v0"
        )))
    }
}

/// The `#[repr(C)]` layout of a sequence of fields in declaration order: each
/// field at its natural alignment, the whole aligned to the maximum field
/// alignment and padded to a multiple of it.
fn aggregate_layout(
    fields: impl IntoIterator<Item = Ty>,
    types: &TypeckResult,
) -> Result<Layout, LayoutError> {
    aggregate_layout_and_offsets(fields, types).map(|(layout, _)| layout)
}

/// The `#[repr(C)]` layout of a sequence of fields, together with the byte
/// offset of each field within the aggregate (declaration order). The offsets
/// are what a backend adds to an aggregate's base address to reach a
/// [`Projection::Field`](tuo_mir::Projection) — the single source of truth for
/// where a field lives, shared by every backend so none invents its own.
fn aggregate_layout_and_offsets(
    fields: impl IntoIterator<Item = Ty>,
    types: &TypeckResult,
) -> Result<(Layout, Vec<u64>), LayoutError> {
    let mut offset = 0u64;
    let mut align = 1u64;
    let mut offsets = Vec::new();
    for field in fields {
        let field_layout = layout_of(&field, types)?;
        offset = align_up(offset, field_layout.align);
        offsets.push(offset);
        offset += field_layout.size;
        align = align.max(field_layout.align);
    }
    Ok((
        Layout {
            size: align_up(offset, align),
            align,
        },
        offsets,
    ))
}

/// The byte offsets of a **struct** or **tuple** value's fields, in declaration
/// order — the offset a backend adds to the aggregate's base address to reach
/// field *n*. For a `Struct` the field types come from the type's shape; for a
/// `Tuple` they are the element types directly.
///
/// # Errors
///
/// [`LayoutError`] if `ty` is not a struct/tuple, is generic, or any field has
/// no v0 layout — the same cases [`layout_of`] refuses.
pub fn struct_field_offsets(ty: &Ty, types: &TypeckResult) -> Result<Vec<u64>, LayoutError> {
    match ty {
        Ty::Tuple(fields) => {
            aggregate_layout_and_offsets(fields.iter().cloned(), types).map(|(_, offs)| offs)
        }
        Ty::Struct(symbol, args) => {
            let shape = types
                .struct_shape(*symbol)
                .ok_or_else(|| LayoutError::new("field offsets of an unknown struct"))?;
            require_monomorphic(&shape.type_params, args, "struct")?;
            aggregate_layout_and_offsets(shape.fields.iter().map(|(_, ty)| ty.clone()), types)
                .map(|(_, offs)| offs)
        }
        _ => Err(LayoutError::new(
            "field offsets requested for a non-struct, non-tuple type",
        )),
    }
}

/// The byte offsets of an enum **variant's payload fields**, measured from the
/// start of the enum value (i.e. already including the leading discriminant).
/// Variant `variant` is the declaration-order index; each payload field is laid
/// out `#[repr(C)]` starting after the [`DISCRIMINANT_SIZE`] tag, aligned to the
/// payload's alignment. Handles user enums and the canonical `Option`/`Result`.
///
/// # Errors
///
/// [`LayoutError`] if `ty` is not an enum-like type, `variant` is out of range,
/// it is generic, or a payload field has no v0 layout.
pub fn variant_field_offsets(
    ty: &Ty,
    variant: usize,
    types: &TypeckResult,
) -> Result<Vec<u64>, LayoutError> {
    let payload: Vec<Ty> = match ty {
        Ty::Enum(symbol, args) => {
            let shape = types
                .enum_shape(*symbol)
                .ok_or_else(|| LayoutError::new("field offsets of an unknown enum"))?;
            require_monomorphic(&shape.type_params, args, "enum")?;
            let (_, fields) = shape
                .variants
                .get(variant)
                .ok_or_else(|| LayoutError::new("enum variant index out of range"))?;
            fields.iter().map(|(_, ty)| ty.clone()).collect()
        }
        // `Some` = variant 0 (payload), `None` = variant 1 (empty) — matching the
        // interpreter and MIR's discriminant numbering.
        Ty::Option(inner) => match variant {
            0 => vec![(**inner).clone()],
            1 => Vec::new(),
            _ => return Err(LayoutError::new("Option variant index out of range")),
        },
        Ty::Result(ok, err) => match variant {
            0 => vec![(**ok).clone()],
            1 => vec![(**err).clone()],
            _ => return Err(LayoutError::new("Result variant index out of range")),
        },
        _ => {
            return Err(LayoutError::new(
                "variant field offsets requested for a non-enum type",
            ));
        }
    };

    // The payload begins after the tag, rounded up to the payload's alignment
    // (matching `enum_layout`), then fields are laid out `#[repr(C)]` from there.
    // A niche-packed value has no tag: its one payload field is the value.
    let (body, mut offsets) = aggregate_layout_and_offsets(payload, types)?;
    if tag_repr(ty) != TagRepr::Tag {
        return Ok(offsets);
    }
    let start = align_up(DISCRIMINANT_SIZE, body.align.max(1));
    for off in &mut offsets {
        *off += start;
    }
    Ok(offsets)
}

/// The layout of an enum: a [`DISCRIMINANT_SIZE`] tag followed by the largest
/// variant's payload, the whole sized/aligned to hold any variant. The
/// discriminant is the variant's declaration-order index (see
/// [`DISCRIMINANT_SIZE`]); the one niche-packed type, `Option[Box[T]]`, never
/// reaches here (see [`tag_repr`]).
fn enum_layout(
    variants: impl IntoIterator<Item = Vec<Ty>>,
    types: &TypeckResult,
) -> Result<Layout, LayoutError> {
    let mut align = DISCRIMINANT_ALIGN;
    let mut payload_size = 0u64;
    for payload in variants {
        // Each variant's payload is itself an aggregate laid out after the tag.
        let body = aggregate_layout(payload, types)?;
        // The payload begins after the tag, rounded up to the payload's align.
        let start = align_up(DISCRIMINANT_SIZE, body.align.max(1));
        payload_size = payload_size.max(start + body.size);
        align = align.max(body.align);
    }
    // If there were no variants at all, the type is still tag-sized.
    let unpadded = payload_size.max(DISCRIMINANT_SIZE);
    Ok(Layout {
        size: align_up(unpadded, align),
        align,
    })
}

#[cfg(test)]
mod tests {
    use super::{ABI_VERSION, Layout, POINTER_SIZE, align_up, layout_of};
    use tuo_types::{FnParam, FnTy, IntKind, ParamMode, Ty, TypeckResult, WrapperKind};

    fn wrap(kind: WrapperKind, inner: Ty) -> Ty {
        Ty::Wrapper(kind, Box::new(inner))
    }

    #[test]
    fn the_abi_is_the_pinned_version() {
        // A deliberate tripwire: bump this in the same commit that changes a
        // layout (or, as with the ADR-0006 effect symbols and the ADR-0009
        // allocator seam, the runtime surface), never silently. Version 8
        // added the ADR-0014 socket effect symbols
        // (listen/bound_port/accept/connect); version 9 added the ADR-0015
        // channel and mutex symbols. Version 13 made the map's value slot a
        // caller-supplied stride and its value a by-pointer argument
        // (ADR-0023 Stage B2), so every `tuo_rt_map_*` signature changed.
        // Version 16 added the owned `String` map value and its
        // per-live-entry `drop_value` callback to `tuo_rt_map_drop`
        // (ADR-0023 Stage B2.2).
        assert_eq!(ABI_VERSION, 19);
    }

    #[test]
    fn map_header_is_three_words() {
        let t = &TypeckResult::default();
        let map = Ty::Map(Box::new(Ty::int()), Box::new(Ty::int()));
        assert_eq!(layout_of(&map, t).unwrap(), Layout::words(3));
        let str_map = Ty::Map(Box::new(Ty::Str), Box::new(Ty::int()));
        assert_eq!(layout_of(&str_map, t).unwrap(), Layout::words(3));
    }

    #[test]
    fn primitives_have_their_exact_widths() {
        let t = &TypeckResult::default();
        assert_eq!(layout_of(&Ty::Unit, t).unwrap(), Layout::ZERO);
        assert_eq!(layout_of(&Ty::Bool, t).unwrap(), Layout::scalar(1));
        assert_eq!(layout_of(&Ty::Char, t).unwrap(), Layout::scalar(4));
        assert_eq!(
            layout_of(&Ty::Int(IntKind::I8), t).unwrap(),
            Layout::scalar(1)
        );
        assert_eq!(
            layout_of(&Ty::Int(IntKind::I32), t).unwrap(),
            Layout::scalar(4)
        );
        assert_eq!(
            layout_of(&Ty::Int(IntKind::I64), t).unwrap(),
            Layout::scalar(8)
        );
        // Isize/Usize are pointer-width, matching the interpreter's 64-bit model.
        assert_eq!(
            layout_of(&Ty::Int(IntKind::Usize), t).unwrap(),
            Layout::scalar(8)
        );
    }

    #[test]
    fn headers_are_pointer_word_tuples() {
        let t = &TypeckResult::default();
        // String/Array are (ptr, len, cap) = 3 words; Str is (ptr, len) = 2.
        assert_eq!(layout_of(&Ty::String, t).unwrap(), Layout::words(3));
        assert_eq!(
            layout_of(&Ty::Array(Box::new(Ty::int())), t).unwrap(),
            Layout::words(3)
        );
        assert_eq!(layout_of(&Ty::Str, t).unwrap(), Layout::words(2));
    }

    #[test]
    fn wrappers_are_a_single_pointer() {
        let t = &TypeckResult::default();
        for kind in [WrapperKind::Box, WrapperKind::Shared, WrapperKind::Weak] {
            assert_eq!(
                layout_of(&wrap(kind, Ty::int()), t).unwrap(),
                Layout::pointer(),
                "{kind:?} is one word"
            );
        }
    }

    #[test]
    fn a_function_value_is_a_single_code_pointer() {
        // ADR-0008 Tier 1: `Ty::Fn` is one pointer-width word, independent of
        // the signature's arity, parameter types, or modes.
        let t = &TypeckResult::default();
        let nullary = Ty::Fn(Box::new(FnTy {
            params: Vec::new(),
            ret: Ty::Unit,
        }));
        assert_eq!(layout_of(&nullary, t).unwrap(), Layout::pointer());
        assert_eq!(layout_of(&nullary, t).unwrap().size, POINTER_SIZE);
        // A different signature (arity, types, modes) has the same layout.
        let binary = Ty::Fn(Box::new(FnTy {
            params: vec![
                FnParam {
                    mode: ParamMode::Take,
                    ty: Ty::int(),
                },
                FnParam {
                    mode: ParamMode::In,
                    ty: Ty::Str,
                },
            ],
            ret: Ty::int(),
        }));
        assert_eq!(layout_of(&binary, t).unwrap(), Layout::pointer());
    }

    #[test]
    fn tuples_pack_in_declaration_order_with_c_padding() {
        let t = &TypeckResult::default();
        // (I8, I32): i8 at 0, pad to 4, i32 at 4..8 → size 8, align 4.
        let pair = Ty::Tuple(vec![Ty::Int(IntKind::I8), Ty::Int(IntKind::I32)]);
        assert_eq!(layout_of(&pair, t).unwrap(), Layout { size: 8, align: 4 });
        // (I8, I8): tightly packed, size 2, align 1.
        let bytes = Ty::Tuple(vec![Ty::Int(IntKind::I8), Ty::Int(IntKind::I8)]);
        assert_eq!(layout_of(&bytes, t).unwrap(), Layout { size: 2, align: 1 });
    }

    #[test]
    fn option_is_a_two_variant_enum_with_an_explicit_tag() {
        let t = &TypeckResult::default();
        // Option[I64]: u32 tag, pad to 8, i64 `Some` payload at 8..16 → size 16,
        // align 8 (`Some` = variant 0, `None` = empty variant 1).
        let opt = Ty::Option(Box::new(Ty::Int(IntKind::I64)));
        assert_eq!(layout_of(&opt, t).unwrap(), Layout { size: 16, align: 8 });
        // Option[Bool]: tag(4) + bool(1) → 5, padded to align 4 → size 8.
        let opt_bool = Ty::Option(Box::new(Ty::Bool));
        assert_eq!(
            layout_of(&opt_bool, t).unwrap(),
            Layout { size: 8, align: 4 }
        );
    }

    #[test]
    fn result_lays_out_to_the_larger_variant() {
        let t = &TypeckResult::default();
        // Result[I64, I8]: tag + max(payload) = tag(4)→pad8 + i64(8) = 16.
        let res = Ty::Result(
            Box::new(Ty::Int(IntKind::I64)),
            Box::new(Ty::Int(IntKind::I8)),
        );
        assert_eq!(layout_of(&res, t).unwrap(), Layout { size: 16, align: 8 });
    }

    #[test]
    fn fixed_arrays_are_inline_with_no_header() {
        let t = &TypeckResult::default();
        // [I8; 3]: size 3, align 1 — no header word anywhere.
        let bytes = Ty::FixedArray(Box::new(Ty::Int(IntKind::I8)), 3);
        assert_eq!(layout_of(&bytes, t).unwrap(), Layout { size: 3, align: 1 });
        // [I64; 4]: size 32, align 8; element i at i * 8.
        let words = Ty::FixedArray(Box::new(Ty::Int(IntKind::I64)), 4);
        assert_eq!(layout_of(&words, t).unwrap(), Layout { size: 32, align: 8 });
        // [I32; 0]: a ZST that still aligns like its element.
        let empty = Ty::FixedArray(Box::new(Ty::Int(IntKind::I32)), 0);
        assert_eq!(layout_of(&empty, t).unwrap(), Layout { size: 0, align: 4 });
        // [(I8, I32); 2]: the element strides at 8 (tail padding included),
        // so the array is 16 bytes, align 4.
        let pair = Ty::Tuple(vec![Ty::Int(IntKind::I8), Ty::Int(IntKind::I32)]);
        let pairs = Ty::FixedArray(Box::new(pair), 2);
        assert_eq!(layout_of(&pairs, t).unwrap(), Layout { size: 16, align: 4 });
        // Nesting: [[I8; 3]; 2] = 6 bytes, align 1.
        let nested = Ty::FixedArray(
            Box::new(Ty::FixedArray(Box::new(Ty::Int(IntKind::I8)), 3)),
            2,
        );
        assert_eq!(layout_of(&nested, t).unwrap(), Layout { size: 6, align: 1 });
    }

    #[test]
    fn fixed_array_element_errors_and_overflow_are_refused() {
        let t = &TypeckResult::default();
        // Element errors propagate: [Never; 2] is refused as Never is.
        let never = Ty::FixedArray(Box::new(Ty::Never), 2);
        assert!(layout_of(&never, t).is_err());
        // Defense in depth: a size that overflows u64 is refused, not wrapped.
        let huge = Ty::FixedArray(Box::new(Ty::Int(IntKind::I64)), u64::MAX / 2);
        assert!(layout_of(&huge, t).is_err());
    }

    #[test]
    fn types_without_a_v0_layout_are_refused() {
        let t = &TypeckResult::default();
        assert!(layout_of(&Ty::Never, t).is_err());
        assert!(layout_of(&Ty::Error, t).is_err());
        assert!(layout_of(&Ty::Range(Box::new(Ty::int())), t).is_err());
    }

    #[test]
    fn align_up_rounds_to_powers_of_two() {
        assert_eq!(align_up(0, 8), 0);
        assert_eq!(align_up(1, 8), 8);
        assert_eq!(align_up(8, 8), 8);
        assert_eq!(align_up(9, 8), 16);
        assert_eq!(align_up(5, 1), 5);
    }

    #[test]
    fn tuple_field_offsets_follow_c_padding() {
        use super::struct_field_offsets;
        let t = &TypeckResult::default();
        // (I8, I32): field 0 at 0, field 1 at 4 (i8 padded up to i32 align).
        let pair = Ty::Tuple(vec![Ty::Int(IntKind::I8), Ty::Int(IntKind::I32)]);
        assert_eq!(struct_field_offsets(&pair, t).unwrap(), vec![0, 4]);
        // (I8, I8): tightly packed, offsets 0 and 1.
        let bytes = Ty::Tuple(vec![Ty::Int(IntKind::I8), Ty::Int(IntKind::I8)]);
        assert_eq!(struct_field_offsets(&bytes, t).unwrap(), vec![0, 1]);
        // (I64, I8, I64): 0, 8, then pad to 16.
        let mixed = Ty::Tuple(vec![
            Ty::Int(IntKind::I64),
            Ty::Int(IntKind::I8),
            Ty::Int(IntKind::I64),
        ]);
        assert_eq!(struct_field_offsets(&mixed, t).unwrap(), vec![0, 8, 16]);
    }

    #[test]
    fn variant_field_offsets_sit_after_the_discriminant() {
        use super::variant_field_offsets;
        let t = &TypeckResult::default();
        // Option[I64]: Some (variant 0) payload is after the tag, padded to 8 →
        // offset 8.
        let opt = Ty::Option(Box::new(Ty::Int(IntKind::I64)));
        assert_eq!(variant_field_offsets(&opt, 0, t).unwrap(), vec![8]);
        // None (variant 1) has no payload.
        assert_eq!(
            variant_field_offsets(&opt, 1, t).unwrap(),
            Vec::<u64>::new()
        );
        // Result[I64, I8]: Ok payload at 8 (pad to 8), Err payload at 4 (tag+align1).
        let res = Ty::Result(
            Box::new(Ty::Int(IntKind::I64)),
            Box::new(Ty::Int(IntKind::I8)),
        );
        assert_eq!(variant_field_offsets(&res, 0, t).unwrap(), vec![8]);
        assert_eq!(variant_field_offsets(&res, 1, t).unwrap(), vec![4]);
    }

    #[test]
    fn an_optional_box_is_a_nullable_pointer_and_nothing_else_is() {
        use super::{TagRepr, tag_repr, variant_field_offsets};
        let t = &TypeckResult::default();
        let boxed = |inner: Ty| Ty::Wrapper(WrapperKind::Box, Box::new(inner));
        let opt_box = Ty::Option(Box::new(boxed(Ty::int())));
        assert_eq!(tag_repr(&opt_box), TagRepr::NullPointer { null_variant: 1 });
        assert_eq!(layout_of(&opt_box, t).unwrap(), Layout::pointer());
        // `Some`'s one field is the pointer itself; `None` has none.
        assert_eq!(variant_field_offsets(&opt_box, 0, t).unwrap(), vec![0]);
        assert_eq!(
            variant_field_offsets(&opt_box, 1, t).unwrap(),
            Vec::<u64>::new()
        );
        // Every other enum-shaped type keeps its tag: an `Option` of anything
        // but a box (a `Shared` may yet be weak-dangling), a `Result` holding a
        // box, and an `Option` of an `Option` of a box, whose outer `None`
        // would otherwise have no bit pattern left.
        for ty in [
            Ty::Option(Box::new(Ty::int())),
            Ty::Option(Box::new(Ty::Wrapper(
                WrapperKind::Shared,
                Box::new(Ty::int()),
            ))),
            Ty::Result(Box::new(boxed(Ty::int())), Box::new(Ty::int())),
            Ty::Option(Box::new(opt_box.clone())),
        ] {
            assert_eq!(tag_repr(&ty), TagRepr::Tag, "{ty:?}");
        }
        let nested = Ty::Option(Box::new(opt_box));
        assert_eq!(
            layout_of(&nested, t).unwrap(),
            Layout { size: 16, align: 8 }
        );
        assert_eq!(variant_field_offsets(&nested, 0, t).unwrap(), vec![8]);
    }

    #[test]
    fn field_offsets_refuse_non_aggregates() {
        use super::{struct_field_offsets, variant_field_offsets};
        let t = &TypeckResult::default();
        assert!(struct_field_offsets(&Ty::int(), t).is_err());
        assert!(variant_field_offsets(&Ty::int(), 0, t).is_err());
        // An out-of-range variant is refused, not silently zero.
        let opt = Ty::Option(Box::new(Ty::Bool));
        assert!(variant_field_offsets(&opt, 2, t).is_err());
    }
}
