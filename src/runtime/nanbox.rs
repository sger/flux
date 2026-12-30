//! NaN-boxing runtime value representation.
//!
//! Encodes all Flux [`Value`] variants in exactly 8 bytes by exploiting the
//! unused quiet-NaN bit patterns of IEEE 754 doubles.
//!
//! # Bit layout
//!
//! ```text
//! IEEE 754 double (64 bits):
//!   [63]     sign
//!   [62:52]  exponent (11 bits)
//!   [51:0]   mantissa (52 bits)
//!
//! A double is NaN when exponent = all-1s and mantissa ≠ 0.
//! A quiet NaN additionally has bit 51 = 1.
//!
//! NaN-box sentinel (marks "this is not a float"):
//!   bits [63:50] = 0x7FFD_  (sign=0, exp=0x7FF, quiet=1, box=1)
//!   i.e.  0x7FFD_0000_0000_0000
//!
//! A double whose top 14 bits are NOT 0x7FFD is stored as-is (raw f64 bits).
//! The canonical IEEE NaN (0x7FF8_0000_0000_0000) is therefore a valid float,
//! not a NaN-box.
//!
//! When bits [63:50] == 0x7FFD:
//!   bits [49:46]  = NanTag (4 bits, 16 possible tags)
//!   bits [45:0]   = payload (46 bits)
//! ```
//!
//! # Integer range
//!
//! Inline integers use a 46-bit signed two's-complement payload, covering
//! ±35_184_372_088_831. Integers outside this range are heap-allocated via
//! [`NanTag::BoxedValue`] exactly like any other heap Value.
//!
//! # Heap values
//!
//! The common heap variants have a tag each, and the payload is the variant's
//! own `Rc` pointer (shifted right 3 bits, as it is 8-byte aligned). So a slot
//! is one reference to the value, like a [`Value`] is, and turning one into the
//! other allocates nothing.
//!
//! The rest ([`NanTag::BoxedValue`]) are rare: `Left` and `Right`,
//! continuations, functions, the compiler's descriptors, and integers too
//! large to be inline. Such a `Value` is put behind an `Rc<Value>` of its own.
//!
//! [`NanBox`]'s `Clone` and `Drop` count references through the pointer.
//! [`NanBox::view`] reads a value without counting.

mod inner {
    use std::marker::PhantomData;
    use std::mem::ManuallyDrop;
    use std::ops::Deref;
    use std::rc::Rc;

    use crate::runtime::{
        closure::Closure,
        cons_cell::ConsCell,
        ctor_id::CtorId,
        hamt::HamtNode,
        value::{AdtValue, Value, drop_value_stackless},
    };

    // ── Bit-layout constants ──────────────────────────────────────────────────

    /// Bits [63:50] that mark a NaN-box (not a real float).
    ///
    /// = sign=0, exp=0x7FF (bits 62:52 all-1), quiet-NaN=1 (bit 51), box=1 (bit 50)
    /// = 0b 0_11111111111_11_00…00 = 0x7FFC_0000_0000_0000
    ///
    /// `NANBOX_SENTINEL` has bits set ONLY in positions [63:50]. This is required
    /// so that `(NANBOX_SENTINEL & SENTINEL_MASK) == NANBOX_SENTINEL` (self-consistent).
    ///
    /// The canonical quiet NaN (0x7FF8_…) has bit 50 = 0 → it does NOT match
    /// the sentinel → floats that are NaN are stored as-is (canonicalized in
    /// `from_float`).
    const NANBOX_SENTINEL: u64 = 0x7FFC_0000_0000_0000;

    /// Mask for bits [63:50]: the fixed region of every NaN-box.
    ///
    /// The mask covers exactly the bits that are fixed in `NANBOX_SENTINEL`.
    /// Tag bits [49:46] and payload bits [45:0] are intentionally excluded.
    const SENTINEL_MASK: u64 = 0xFFFC_0000_0000_0000;

    /// Bit position of the lowest tag bit.
    const TAG_SHIFT: u32 = 46;

    /// 4-bit tag mask (applied after shifting).
    const TAG_MASK: u64 = 0xF;

    /// 46-bit payload mask.
    const PAYLOAD_MASK: u64 = (1u64 << 46) - 1;

    /// Minimum value representable as an inline 46-bit signed integer.
    pub const MIN_INLINE_INT: i64 = -(1i64 << 45); // -35_184_372_088_832

    /// Maximum value representable as an inline 46-bit signed integer.
    pub const MAX_INLINE_INT: i64 = (1i64 << 45) - 1; // 35_184_372_088_831

    // ── Tag enum ─────────────────────────────────────────────────────────────

    /// 4-bit discriminant embedded in a NaN-box.
    ///
    /// All sixteen are taken. The heap tags are the last ones, so that one
    /// comparison tells whether a slot holds a pointer
    /// ([`NanBox::is_heap_pointer`]).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[repr(u8)]
    pub enum NanTag {
        /// 46-bit signed integer (inline).
        Integer = 0x0,
        /// Boolean: payload 0 = false, 1 = true.
        Boolean = 0x1,
        /// `Value::None`.
        None = 0x2,
        /// `Value::Uninit` — VM-internal stack sentinel.
        Uninit = 0x3,
        /// `Value::EmptyList`.
        EmptyList = 0x4,
        /// `Value::AdtUnit`. Payload holds the constructor's address (>> 3).
        /// Names are never freed, so there is nothing to count.
        AdtUnit = 0x5,
        /// `Value::Unit`.
        Unit = 0x6,
        /// The first heap tag: an `Rc<Value>` for any variant without a tag of
        /// its own.
        BoxedValue = 0x7,
        String = 0x8,
        Some = 0x9,
        Closure = 0xA,
        Array = 0xB,
        Tuple = 0xC,
        Adt = 0xD,
        Cons = 0xE,
        HashMap = 0xF,
    }

    impl NanTag {
        #[inline(always)]
        fn from_u8(v: u8) -> Self {
            debug_assert!(v <= NanTag::HashMap as u8);
            // SAFETY: every caller masks `v` to four bits, and all sixteen
            // values are tags.
            unsafe { std::mem::transmute::<u8, NanTag>(v) }
        }
    }

    /// The bits of the first heap tag with an empty payload, and how many bit
    /// patterns there are from it to the end of the NaN-boxes.
    const FIRST_HEAP: u64 = NANBOX_SENTINEL | ((NanTag::BoxedValue as u64) << TAG_SHIFT);
    const HEAP_SPAN: u64 = 0x8000_0000_0000_0000 - FIRST_HEAP;

    // ── NanBox ────────────────────────────────────────────────────────────────

    /// An 8-byte NaN-boxed runtime value.
    ///
    /// Every Flux [`Value`] variant can be round-tripped through `NanBox` via
    /// [`NanBox::from_value`] / [`NanBox::to_value`] without observable change.
    ///
    /// ## Safety invariant
    ///
    /// When the tag is a heap tag, the payload is a pointer from
    /// `Rc::into_raw`, shifted right 3 bits, to the type that tag stands for,
    /// and the `NanBox` owns one strong reference. `Clone` adds one and `Drop`
    /// gives it back. Nothing else may change the count through the payload.
    #[derive(Debug)]
    #[repr(transparent)]
    pub struct NanBox(u64);

    // ── Internal constructors ─────────────────────────────────────────────────

    impl NanBox {
        /// Encode a tag + 46-bit payload as a NaN-box.
        #[inline(always)]
        fn from_tag_payload(tag: NanTag, payload: u64) -> Self {
            debug_assert!(payload <= PAYLOAD_MASK, "payload exceeds 46 bits");
            NanBox(NANBOX_SENTINEL | ((tag as u64) << TAG_SHIFT) | payload)
        }

        /// Whether this slot owns a reference to a heap value.
        #[inline(always)]
        fn is_heap_pointer(&self) -> bool {
            self.0.wrapping_sub(FIRST_HEAP) < HEAP_SPAN
        }

        /// Takes over the reference `rc` holds.
        #[inline(always)]
        fn from_rc<T>(tag: NanTag, rc: Rc<T>) -> Self {
            const { assert!(align_of::<T>() >= 8, "the payload drops three low bits") };
            let address = Rc::into_raw(rc).expose_provenance() as u64;
            debug_assert_eq!(address & 0x7, 0, "Rc pointer is not 8-byte aligned");
            debug_assert!(address >> 3 <= PAYLOAD_MASK, "pointer exceeds the payload");
            NanBox::from_tag_payload(tag, address >> 3)
        }

        /// The heap pointer in the payload.
        ///
        /// # Safety
        /// The tag must be the heap tag that stands for `T`.
        #[inline(always)]
        unsafe fn pointer<T>(&self) -> *const T {
            debug_assert!(self.is_heap_pointer());
            std::ptr::with_exposed_provenance((self.payload() << 3) as usize)
        }

        /// The value in this slot, with the slot's own reference in it: the
        /// count doesn't change.
        ///
        /// # Safety
        /// The slot and the result own the same reference, so only one of them
        /// may be dropped. For a `BoxedValue` it is the box's reference to
        /// the parts of the value, and neither the result nor a part of it may
        /// be dropped while the box is alive.
        #[inline(always)]
        unsafe fn read(&self) -> Value {
            if self.is_float() {
                return Value::Float(self.as_float());
            }
            // SAFETY: by the type's invariant, each tag's pointer is an `Rc`
            // of the type read here.
            unsafe {
                match self.tag() {
                    NanTag::Integer => Value::Integer(self.as_int()),
                    NanTag::Boolean => Value::Boolean(self.as_bool()),
                    NanTag::None => Value::None,
                    NanTag::Unit => Value::Unit,
                    NanTag::Uninit => Value::Uninit,
                    NanTag::EmptyList => Value::EmptyList,
                    NanTag::AdtUnit => Value::AdtUnit(CtorId::from_address(self.payload() << 3)),
                    NanTag::String => Value::String(Rc::from_raw(self.pointer())),
                    NanTag::Some => Value::Some(Rc::from_raw(self.pointer())),
                    NanTag::Closure => Value::Closure(Rc::from_raw(self.pointer())),
                    NanTag::Array => Value::Array(Rc::from_raw(self.pointer())),
                    NanTag::Tuple => Value::Tuple(Rc::from_raw(self.pointer())),
                    NanTag::Adt => Value::Adt(Rc::from_raw(self.pointer())),
                    NanTag::Cons => Value::Cons(Rc::from_raw(self.pointer())),
                    NanTag::HashMap => Value::HashMap(Rc::from_raw(self.pointer())),
                    NanTag::BoxedValue => std::ptr::read(self.pointer::<Value>()),
                }
            }
        }

        /// Gives back this slot's reference. The slot must not be used again.
        #[inline(never)]
        fn release(&mut self) {
            // SAFETY: the slot owns the reference it gives back here.
            unsafe {
                if self.tag() == NanTag::BoxedValue {
                    if let Some(value) = Rc::into_inner(Rc::from_raw(self.pointer::<Value>())) {
                        drop_value_stackless(value);
                    }
                } else {
                    drop_value_stackless(self.read());
                }
            }
        }
    }

    /// The value in a slot, read without adding a reference.
    pub struct SlotView<'a> {
        value: ManuallyDrop<Value>,
        slot: PhantomData<&'a NanBox>,
    }

    impl Deref for SlotView<'_> {
        type Target = Value;

        #[inline(always)]
        fn deref(&self) -> &Value {
            &self.value
        }
    }

    // ── Public API ────────────────────────────────────────────────────────────

    impl NanBox {
        /// The value in this slot, without adding a reference to it.
        #[inline(always)]
        pub fn view(&self) -> SlotView<'_> {
            // SAFETY: the view never drops the value, and it can't outlive the
            // slot, whose reference keeps the value alive.
            SlotView { value: ManuallyDrop::new(unsafe { self.read() }), slot: PhantomData }
        }

        /// How many slots share this slot's own `Rc<Value>`. `None` for a
        /// value that isn't put in one, whose slots are its references.
        pub fn sharers(&self) -> Option<usize> {
            if self.is_float() || self.tag() != NanTag::BoxedValue {
                return None;
            }
            // SAFETY: the slot owns a reference to the `Rc<Value>`, and
            // `ManuallyDrop` leaves the count as it is.
            let shared = unsafe { ManuallyDrop::new(Rc::from_raw(self.pointer::<Value>())) };
            Some(Rc::strong_count(&shared))
        }

        /// Whether `other` refers to the same heap value (not an equal one).
        pub fn same_pointer(&self, other: &NanBox) -> bool {
            self.is_heap_pointer() && self.0 == other.0
        }

        /// Whether one of `value`'s references is this slot's: the same heap
        /// value, and not in a box of its own.
        pub fn refers_to(&self, value: &Value) -> bool {
            match (&*self.view(), value) {
                (Value::String(a), Value::String(b)) => Rc::ptr_eq(a, b),
                (Value::Some(a), Value::Some(b)) => Rc::ptr_eq(a, b),
                (Value::Closure(a), Value::Closure(b)) => Rc::ptr_eq(a, b),
                (Value::Array(a), Value::Array(b)) | (Value::Tuple(a), Value::Tuple(b)) => {
                    Rc::ptr_eq(a, b)
                }
                (Value::Adt(a), Value::Adt(b)) => Rc::ptr_eq(a, b),
                (Value::Cons(a), Value::Cons(b)) => Rc::ptr_eq(a, b),
                (Value::HashMap(a), Value::HashMap(b)) => Rc::ptr_eq(a, b),
                _ => false,
            }
        }

        /// The integer, if this slot holds one inline.
        #[inline(always)]
        pub fn as_inline_int(&self) -> Option<i64> {
            const INTEGER: u64 =
                (NANBOX_SENTINEL | ((NanTag::Integer as u64) << TAG_SHIFT)) >> TAG_SHIFT;
            (self.0 >> TAG_SHIFT == INTEGER).then(|| self.as_int())
        }

        /// Whether this slot holds the `Value::Uninit` sentinel.
        #[inline(always)]
        pub fn is_uninit(&self) -> bool {
            self.0 == NanBox::from_uninit().0
        }

        /// Returns `true` if this value is a raw IEEE 754 double (not a NaN-box).
        #[inline(always)]
        pub fn is_float(&self) -> bool {
            (self.0 & SENTINEL_MASK) != NANBOX_SENTINEL
        }

        /// Returns the 4-bit [`NanTag`] discriminant.
        ///
        /// # Panics (debug)
        /// Panics if called on a float NaN-box (i.e., `is_float()` is true).
        #[inline(always)]
        pub fn tag(&self) -> NanTag {
            debug_assert!(!self.is_float(), "tag() called on a float NanBox");
            NanTag::from_u8(((self.0 >> TAG_SHIFT) & TAG_MASK) as u8)
        }

        /// Returns the 46-bit payload.
        #[inline(always)]
        pub fn payload(&self) -> u64 {
            self.0 & PAYLOAD_MASK
        }

        /// Encode a `f64`.
        ///
        /// All NaN values are canonicalized to `f64::NAN` (0x7FF8_0000_0000_0000)
        /// because some quiet-NaN bit patterns with bit 50 = 1 would collide with
        /// the NaN-box sentinel (0x7FFC_…). Flux semantics do not distinguish
        /// between NaN bit patterns, so canonicalization is lossless.
        ///
        /// Valid non-NaN floats (including ±infinity) are stored as-is.
        #[inline(always)]
        pub fn from_float(f: f64) -> Self {
            if f.is_nan() {
                // Canonical quiet NaN: 0x7FF8_0000_0000_0000.
                // This has bit50 = 0, so it never matches the NaN-box sentinel.
                NanBox(f64::NAN.to_bits())
            } else {
                NanBox(f.to_bits())
            }
        }

        /// Encode a 64-bit signed integer.
        ///
        /// Integers in `[MIN_INLINE_INT, MAX_INLINE_INT]` are stored inline.
        /// Integers outside that range are heap-boxed as `Rc<Value>`.
        #[inline]
        pub fn from_int(n: i64) -> Self {
            if (MIN_INLINE_INT..=MAX_INLINE_INT).contains(&n) {
                // Sign-extend into 46 bits: mask to 46 bits.
                let payload = (n as u64) & PAYLOAD_MASK;
                NanBox::from_tag_payload(NanTag::Integer, payload)
            } else {
                NanBox::from_rc(NanTag::BoxedValue, Rc::new(Value::Integer(n)))
            }
        }

        /// Encode a boolean.
        #[inline(always)]
        pub fn from_bool(b: bool) -> Self {
            NanBox::from_tag_payload(NanTag::Boolean, b as u64)
        }

        /// Encode `Value::None`.
        #[inline(always)]
        pub fn from_none() -> Self {
            NanBox::from_tag_payload(NanTag::None, 0)
        }

        /// Encode `Value::Unit`.
        #[inline(always)]
        pub fn from_unit() -> Self {
            NanBox::from_tag_payload(NanTag::Unit, 0)
        }

        /// Encode `Value::Uninit`.
        #[inline(always)]
        pub fn from_uninit() -> Self {
            NanBox::from_tag_payload(NanTag::Uninit, 0)
        }

        /// Encode `Value::EmptyList`.
        #[inline(always)]
        pub fn from_empty_list() -> Self {
            NanBox::from_tag_payload(NanTag::EmptyList, 0)
        }

        // ── Decoding ─────────────────────────────────────────────────────────

        /// Decode as `f64`. Only valid when `is_float()` is true.
        #[inline(always)]
        pub fn as_float(&self) -> f64 {
            debug_assert!(self.is_float());
            f64::from_bits(self.0)
        }

        /// Decode as a signed integer.
        ///
        /// Sign-extends the 46-bit payload to 64 bits.
        #[inline(always)]
        pub fn as_int(&self) -> i64 {
            debug_assert_eq!(self.tag(), NanTag::Integer);
            // Sign-extend: shift left to put sign bit at top, then arithmetic shift right
            let payload = (self.0 & PAYLOAD_MASK) as i64;
            (payload << (64 - 46)) >> (64 - 46)
        }

        /// Decode as a boolean.
        #[inline(always)]
        pub fn as_bool(&self) -> bool {
            debug_assert_eq!(self.tag(), NanTag::Boolean);
            self.payload() != 0
        }

        // ── Value conversion ──────────────────────────────────────────────────

        /// Encode a [`Value`] as a [`NanBox`].
        ///
        /// The slot takes over the reference `v` holds. Only the variants that
        /// have no tag of their own allocate.
        #[inline]
        pub fn from_value(v: Value) -> Self {
            match v {
                Value::Float(f) => NanBox::from_float(f),
                Value::Integer(n) => NanBox::from_int(n),
                Value::Boolean(b) => NanBox::from_bool(b),
                Value::None => NanBox::from_none(),
                Value::Unit => NanBox::from_unit(),
                Value::Uninit => NanBox::from_uninit(),
                Value::EmptyList => NanBox::from_empty_list(),
                Value::AdtUnit(id) => NanBox::from_tag_payload(NanTag::AdtUnit, id.address() >> 3),
                Value::String(rc) => NanBox::from_rc(NanTag::String, rc),
                Value::Some(rc) => NanBox::from_rc(NanTag::Some, rc),
                Value::Closure(rc) => NanBox::from_rc(NanTag::Closure, rc),
                Value::Array(rc) => NanBox::from_rc(NanTag::Array, rc),
                Value::Tuple(rc) => NanBox::from_rc(NanTag::Tuple, rc),
                Value::Adt(rc) => NanBox::from_rc(NanTag::Adt, rc),
                Value::Cons(rc) => NanBox::from_rc(NanTag::Cons, rc),
                Value::HashMap(rc) => NanBox::from_rc(NanTag::HashMap, rc),
                Value::Left(_)
                | Value::Right(_)
                | Value::ReturnValue(_)
                | Value::Function(_)
                | Value::Continuation(_)
                | Value::HandlerDescriptor(_)
                | Value::PerformDescriptor(_) => NanBox::from_rc(NanTag::BoxedValue, Rc::new(v)),
            }
        }

        /// Decode a [`NanBox`] back into a [`Value`], which takes over the
        /// slot's reference.
        #[inline]
        pub fn to_value(self) -> Value {
            let slot = ManuallyDrop::new(self);
            // SAFETY: `slot` is never dropped, so the result is the only owner
            // of the reference. A boxed value leaves its box if no other slot
            // shares it, and is copied, with its parts counted, if one does.
            unsafe {
                if !slot.is_float() && slot.tag() == NanTag::BoxedValue {
                    return Rc::unwrap_or_clone(Rc::from_raw(slot.pointer::<Value>()));
                }
                slot.read()
            }
        }
    }

    // ── Clone ─────────────────────────────────────────────────────────────────

    impl Clone for NanBox {
        #[inline]
        fn clone(&self) -> Self {
            if self.is_heap_pointer() {
                // SAFETY: each tag's pointer is an `Rc` of the type named here,
                // and the slot keeps it alive.
                unsafe {
                    match self.tag() {
                        NanTag::String => Rc::increment_strong_count(self.pointer::<String>()),
                        NanTag::Some | NanTag::BoxedValue => {
                            Rc::increment_strong_count(self.pointer::<Value>())
                        }
                        NanTag::Closure => Rc::increment_strong_count(self.pointer::<Closure>()),
                        NanTag::Array | NanTag::Tuple => {
                            Rc::increment_strong_count(self.pointer::<Vec<Value>>())
                        }
                        NanTag::Adt => Rc::increment_strong_count(self.pointer::<AdtValue>()),
                        NanTag::Cons => Rc::increment_strong_count(self.pointer::<ConsCell>()),
                        NanTag::HashMap => Rc::increment_strong_count(self.pointer::<HamtNode>()),
                        NanTag::Integer
                        | NanTag::Boolean
                        | NanTag::None
                        | NanTag::Uninit
                        | NanTag::EmptyList
                        | NanTag::AdtUnit
                        | NanTag::Unit => {}
                    }
                }
            }
            NanBox(self.0)
        }
    }

    // ── Drop ──────────────────────────────────────────────────────────────────

    impl Drop for NanBox {
        #[inline(always)]
        fn drop(&mut self) {
            if self.is_heap_pointer() {
                self.release();
            }
        }
    }

    // ── PartialEq ─────────────────────────────────────────────────────────────

    impl PartialEq for NanBox {
        fn eq(&self, other: &Self) -> bool {
            // Bit-identical NaN-boxes are equal, *except* that NaN != NaN per
            // IEEE 754. For floats we delegate to f64's PartialEq.
            if self.is_float() && other.is_float() {
                return self.as_float() == other.as_float();
            }
            // For NaN-boxed values, bit identity suffices: two NanBoxes with
            // the same bits encode the same value (same tag + same payload, or
            // same `Rc` pointer).
            self.0 == other.0
        }
    }

    // ── Display ───────────────────────────────────────────────────────────────

    impl std::fmt::Display for NanBox {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "{}", *self.view())
        }
    }

    // ── Tests ─────────────────────────────────────────────────────────────────

    #[cfg(test)]
    mod tests {
        use std::sync::Arc;

        use crate::runtime::{
            compiled_function::CompiledFunction,
            hamt::{hamt_empty, hamt_insert},
            hash_key::HashKey,
            value::AdtFields,
        };

        use super::*;

        fn roundtrip(v: Value) -> Value {
            NanBox::from_value(v).to_value()
        }

        #[test]
        fn nanbox_size_is_8_bytes() {
            assert_eq!(std::mem::size_of::<NanBox>(), 8);
        }

        #[test]
        fn float_roundtrip() {
            assert_eq!(
                roundtrip(Value::Float(std::f64::consts::PI)),
                Value::Float(std::f64::consts::PI)
            );
            assert_eq!(roundtrip(Value::Float(0.0)), Value::Float(0.0));
            assert_eq!(roundtrip(Value::Float(-1.5)), Value::Float(-1.5));
            // NaN round-trips as NaN (PartialEq returns false for NaN, so check bits)
            let nan_in = Value::Float(f64::NAN);
            let nan_out = roundtrip(nan_in);
            assert!(matches!(nan_out, Value::Float(f) if f.is_nan()));
        }

        #[test]
        fn float_is_not_nanbox() {
            let nb = NanBox::from_float(1.0);
            assert!(nb.is_float());
            let nb_nan = NanBox::from_float(f64::NAN);
            assert!(nb_nan.is_float());
        }

        #[test]
        fn integer_inline_roundtrip() {
            for n in [0i64, 1, -1, 42, -42, MIN_INLINE_INT, MAX_INLINE_INT] {
                let nb = NanBox::from_int(n);
                assert!(!nb.is_float());
                assert_eq!(nb.tag(), NanTag::Integer);
                assert_eq!(nb.as_int(), n, "failed for n={}", n);
                assert_eq!(roundtrip(Value::Integer(n)), Value::Integer(n));
            }
        }

        #[test]
        fn integer_overflow_roundtrip() {
            // Integers outside the 46-bit range go through BoxedValue.
            let big = MAX_INLINE_INT + 1;
            let small = MIN_INLINE_INT - 1;
            assert_eq!(roundtrip(Value::Integer(big)), Value::Integer(big));
            assert_eq!(roundtrip(Value::Integer(small)), Value::Integer(small));
            assert_eq!(roundtrip(Value::Integer(i64::MAX)), Value::Integer(i64::MAX));
            assert_eq!(roundtrip(Value::Integer(i64::MIN)), Value::Integer(i64::MIN));
        }

        #[test]
        fn boolean_roundtrip() {
            assert_eq!(roundtrip(Value::Boolean(true)), Value::Boolean(true));
            assert_eq!(roundtrip(Value::Boolean(false)), Value::Boolean(false));
        }

        #[test]
        fn immediate_variants_roundtrip() {
            assert_eq!(roundtrip(Value::None), Value::None);
            assert_eq!(roundtrip(Value::Unit), Value::Unit);
            assert_eq!(roundtrip(Value::Uninit), Value::Uninit);
            assert_eq!(roundtrip(Value::EmptyList), Value::EmptyList);
        }

        #[test]
        fn string_roundtrip() {
            let v = Value::String(Rc::new("hello".to_string()));
            assert_eq!(roundtrip(v.clone()), v);
        }

        #[test]
        fn array_roundtrip() {
            let v = Value::Array(Rc::new(vec![Value::Integer(1), Value::Integer(2)]));
            assert_eq!(roundtrip(v.clone()), v);
        }

        #[test]
        fn adt_unit_roundtrip() {
            let v = Value::AdtUnit(CtorId::new("Red"));
            assert_eq!(roundtrip(v.clone()), v);
            assert!(!NanBox::from_value(v).is_heap_pointer());
        }

        #[test]
        fn adt_roundtrip() {
            let v = Value::Adt(Rc::new(AdtValue {
                constructor: CtorId::new("Node"),
                fields: AdtFields::from_vec(vec![Value::Integer(1), Value::Integer(2)]),
            }));
            assert_eq!(roundtrip(v.clone()), v);
        }

        #[test]
        fn some_left_right_roundtrip() {
            let v = Value::Some(Rc::new(Value::Integer(42)));
            assert_eq!(roundtrip(v.clone()), v);
            let l = Value::Left(Rc::new(Value::Boolean(true)));
            assert_eq!(roundtrip(l.clone()), l);
            let r = Value::Right(Rc::new(Value::None));
            assert_eq!(roundtrip(r.clone()), r);
        }

        /// A slot holding `rc`'s value, for each step a slot goes through.
        /// `rc` itself is one reference throughout.
        fn check_counts<T>(rc: Rc<T>, tag: NanTag, wrap: fn(Rc<T>) -> Value) {
            let slot = NanBox::from_value(wrap(rc.clone()));
            assert_eq!(slot.tag(), tag);
            assert_eq!(Rc::strong_count(&rc), 2, "{tag:?}: a slot is one reference");

            {
                let view = slot.view();
                assert_eq!(*view, wrap(rc.clone()));
                assert_eq!(Rc::strong_count(&rc), 2, "{tag:?}: a view adds none");
            }
            assert_eq!(Rc::strong_count(&rc), 2, "{tag:?}: a view gives none back");
            assert_eq!(slot.refers_to(&wrap(rc.clone())), slot.sharers().is_none(), "{tag:?}");

            let copy = slot.clone();
            assert!(slot.same_pointer(&copy));
            match slot.sharers() {
                Some(sharers) => assert_eq!((sharers, Rc::strong_count(&rc)), (2, 2), "{tag:?}"),
                None => assert_eq!(Rc::strong_count(&rc), 3, "{tag:?}: a copy adds one"),
            }
            drop(slot);
            assert_eq!(Rc::strong_count(&rc), 2, "{tag:?}: a dropped slot gives one back");

            let value = copy.to_value();
            assert_eq!(Rc::strong_count(&rc), 2, "{tag:?}: decoding moves the reference");
            drop(NanBox::from_value(value));
            assert_eq!(Rc::strong_count(&rc), 1, "{tag:?}: nothing is left behind");

            // Decoding one of two slots leaves the other's reference.
            let one = NanBox::from_value(wrap(rc.clone()));
            let other = one.clone();
            let value = one.to_value();
            assert_eq!(Rc::strong_count(&rc), 3, "{tag:?}: a value and a slot");
            drop(other);
            assert_eq!(Rc::strong_count(&rc), 2, "{tag:?}: the value lives on");
            drop(value);
            assert_eq!(Rc::strong_count(&rc), 1, "{tag:?}: nothing is left behind");
        }

        #[test]
        fn a_slot_counts_one_reference_for_every_heap_tag_ki276() {
            let one = Value::Integer(1);
            check_counts(Rc::new("text".to_string()), NanTag::String, Value::String);
            check_counts(Rc::new(one.clone()), NanTag::Some, Value::Some);
            check_counts(Rc::new(vec![one.clone()]), NanTag::Array, Value::Array);
            check_counts(Rc::new(vec![one.clone()]), NanTag::Tuple, Value::Tuple);
            check_counts(
                Rc::new(ConsCell::new(one.clone(), Value::EmptyList)),
                NanTag::Cons,
                Value::Cons,
            );
            check_counts(
                Rc::new(AdtValue {
                    constructor: CtorId::new("Box"),
                    fields: AdtFields::One(one.clone()),
                }),
                NanTag::Adt,
                Value::Adt,
            );
            let function = CompiledFunction::new(vec![], 0, 0, None);
            check_counts(
                Rc::new(Closure::new(Arc::new(function), vec![])),
                NanTag::Closure,
                Value::Closure,
            );
            let map = hamt_insert(&hamt_empty(), HashKey::Integer(1), one.clone());
            check_counts(map, NanTag::HashMap, Value::HashMap);
            check_counts(Rc::new(one.clone()), NanTag::BoxedValue, Value::Left);
            check_counts(Rc::new(one), NanTag::BoxedValue, Value::Right);
        }

        #[test]
        fn only_a_heap_slot_holds_a_pointer() {
            for value in [
                Value::Integer(MIN_INLINE_INT),
                Value::Integer(MAX_INLINE_INT),
                Value::Boolean(true),
                Value::None,
                Value::Uninit,
                Value::EmptyList,
                Value::Unit,
                Value::AdtUnit(CtorId::new("Red")),
                Value::Float(0.0),
                Value::Float(-0.0),
                Value::Float(f64::MAX),
                Value::Float(f64::MIN),
                Value::Float(f64::INFINITY),
                Value::Float(f64::NEG_INFINITY),
                Value::Float(f64::NAN),
                Value::Float(-f64::NAN),
            ] {
                assert!(!NanBox::from_value(value.clone()).is_heap_pointer(), "{value:?}");
            }
            assert!(NanBox::from_int(MAX_INLINE_INT + 1).is_heap_pointer());
        }

        #[test]
        fn only_an_inline_integer_is_read_as_one() {
            for n in [0, -1, MIN_INLINE_INT, MAX_INLINE_INT] {
                assert_eq!(NanBox::from_int(n).as_inline_int(), Some(n));
            }
            assert_eq!(NanBox::from_int(i64::MAX).as_inline_int(), None);
            for value in [Value::Float(1.0), Value::Boolean(true), Value::None] {
                assert_eq!(NanBox::from_value(value).as_inline_int(), None);
            }
        }

        /// The last reference to a deep value frees it without a stack frame
        /// for each level.
        #[test]
        fn a_deep_value_is_dropped_without_recursion() {
            let mut value = Value::Integer(0);
            for level in 0..200_000 {
                value = match level % 3 {
                    0 => Value::Some(Rc::new(value)),
                    1 => Value::Tuple(Rc::new(vec![Value::None, value])),
                    _ => Value::Adt(Rc::new(AdtValue {
                        constructor: CtorId::new("Wrap"),
                        fields: AdtFields::One(value),
                    })),
                };
            }
            drop(NanBox::from_value(value));
        }

        #[test]
        fn payload_sign_extension() {
            // -1 should round-trip correctly (all-ones in 46 bits, sign-extended to i64)
            assert_eq!(roundtrip(Value::Integer(-1)), Value::Integer(-1));
            assert_eq!(roundtrip(Value::Integer(-100)), Value::Integer(-100));
            assert_eq!(roundtrip(Value::Integer(MIN_INLINE_INT)), Value::Integer(MIN_INLINE_INT));
        }
    }
}

pub use inner::{MAX_INLINE_INT, MIN_INLINE_INT, NanBox, NanTag, SlotView};
