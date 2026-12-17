//! Numeric array arguments, read by this crate rather than by wasm-bindgen
//! (#2276).
//!
//! wasm-bindgen's glue copies a `&[f64]` or `&[u8]` parameter by asking the
//! value for its `length` and allocating that many elements in linear memory
//! before any of this crate's code runs. An array-like such as
//! `{ length: -1 }` or `{ length: 1e12 }` then reaches an allocation the
//! module cannot make, and it traps with `unreachable`. So these parameters
//! cross as a `JsValue` and are read here: the length must be a whole number
//! of elements, the memory is reserved without aborting, and anything else is
//! refused as `invalid_option`.
//!
//! What is accepted is what the glue read correctly: a typed array, or any
//! object with a whole-number `length`, each element converted as
//! `TypedArray.prototype.set` converts it. Anything else is refused. The glue
//! read a number, a `Set` or a `DataView` as no elements at all (so
//! `contours(field, 5)` chose its own levels in silence), a string one
//! character at a time, and threw a `TypeError` on `null`.
//!
//! An exception raised while the value is read, by its own `length` or
//! element getter, a proxy, a `valueOf`, or by `set` itself (a BigInt array),
//! is not a refusal: it reaches the caller unchanged, as
//! [`ReadError::Thrown`], with the handle's borrow released ([`guarded`]).

use js_sys::{ArrayBuffer, Object, Reflect, Uint8Array};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use crate::{ReadError, guarded, throw};

#[wasm_bindgen]
extern "C" {
    /// `Float64Array.prototype.set.call(dst, src)`: `src`'s elements written
    /// into `dst`, a view of linear memory. With `catch`, so an exception
    /// from a getter, a `valueOf` or a BigInt array comes back here, to be
    /// rethrown inside [`guarded`].
    #[wasm_bindgen(catch, js_namespace = Float64Array, js_name = "prototype.set.call")]
    fn fill_f64(dst: &mut [f64], src: &JsValue) -> Result<(), JsValue>;

    /// The same for bytes.
    #[wasm_bindgen(catch, js_namespace = Uint8Array, js_name = "prototype.set.call")]
    fn fill_u8(dst: &mut [u8], src: &JsValue) -> Result<(), JsValue>;
}

/// `value` as `f64`s, refusing a value that is not an array or array-like, or
/// that is longer than linear memory can hold.
pub(crate) fn f64_array(value: JsValue, what: &'static str) -> Result<Vec<f64>, ReadError> {
    guarded(move || read(&value, what, 0.0, fill_f64))
}

/// `value` as bytes, refused as [`f64_array`] refuses.
pub(crate) fn byte_array(value: JsValue, what: &'static str) -> Result<Vec<u8>, ReadError> {
    guarded(move || read(&value, what, 0, fill_u8))
}

fn read<T: Clone>(
    value: &JsValue,
    what: &str,
    zero: T,
    fill: fn(&mut [T], &JsValue) -> Result<(), JsValue>,
) -> Result<Vec<T>, JsValue> {
    let mut out = reserved(value, what, zero)?;
    let before = memory_buffer();
    fill(&mut out, value).unwrap_or_else(|e| wasm_bindgen::throw_val(e));
    // `set` writes into a view of linear memory. A getter or `valueOf` that
    // calls back into this module and grows memory detaches that view, and
    // `set` then drops each later element without an error, so the vector
    // would hold zeros where the caller's values were.
    if !Object::is(&before, &memory_buffer()) {
        return Err(refuse(format!(
            "{what} could not be read: reading its elements called back into this module"
        )));
    }
    Ok(out)
}

/// The `ArrayBuffer` behind linear memory, which is a new one after it grows.
fn memory_buffer() -> JsValue {
    wasm_bindgen::memory()
        .unchecked_into::<js_sys::WebAssembly::Memory>()
        .buffer()
}

/// A vector of `value`'s length, filled with `zero`, allocated without
/// aborting.
fn reserved<T: Clone>(value: &JsValue, what: &str, zero: T) -> Result<Vec<T>, JsValue> {
    let len = length_of(value, what)?;
    let mut out = Vec::new();
    if out.try_reserve_exact(len).is_err() {
        return Err(refuse(format!(
            "{what} has {len} elements, more than this module's memory can hold"
        )));
    }
    out.resize(len, zero);
    Ok(out)
}

/// The number of elements `value` holds: a whole number from zero up to
/// `Number.MAX_SAFE_INTEGER` that fits in `usize`.
///
/// A typed array's length is read with the intrinsic
/// `%TypedArray%.prototype.length` getter, which a subclass or an own property
/// can't override, and which is the count `set` copies. It throws for a
/// `DataView`, which is refused. Anything else is asked for its `length`.
fn length_of(value: &JsValue, what: &str) -> Result<usize, JsValue> {
    if !value.is_object() {
        let kind = if value.is_null() {
            "null".to_string()
        } else {
            value.js_typeof().as_string().unwrap_or_default()
        };
        return Err(refuse(format!(
            "{what} must be an array or a typed array, not {kind}"
        )));
    }
    let length = if ArrayBuffer::is_view(value) {
        typed_array_length(value).map_err(|_| {
            refuse(format!(
                "{what} must be an array or a typed array, not a DataView"
            ))
        })?
    } else {
        Reflect::get(value, &"length".into()).unwrap_or_else(|e| wasm_bindgen::throw_val(e))
    };
    let Some(n) = length.as_f64() else {
        return Err(refuse(format!(
            "{what} must be an array or a typed array: it has no numeric length"
        )));
    };
    // 2^53 - 1, `Number.MAX_SAFE_INTEGER`: the most `length` an array-like
    // can mean.
    let safe = 9_007_199_254_740_991.0;
    if !(n.is_finite() && n >= 0.0 && n.fract() == 0.0 && n <= safe) {
        return Err(refuse(format!(
            "{what} has a length of {n}, which is not a whole number of elements"
        )));
    }
    // Exact: `n` is a whole number no larger than 2^53 - 1.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = n as u64;
    usize::try_from(n).map_err(|_| {
        refuse(format!(
            "{what} has {n} elements, more than this module's memory can hold"
        ))
    })
}

/// `%TypedArray%.prototype.length` called on `value`.
fn typed_array_length(value: &JsValue) -> Result<JsValue, JsValue> {
    let proto =
        Object::get_prototype_of(&Object::get_prototype_of(&Uint8Array::new_with_length(0)));
    let descriptor = Object::get_own_property_descriptor(&proto, &"length".into());
    let getter: js_sys::Function = Reflect::get(&descriptor, &"get".into())?.unchecked_into();
    getter.call0(value)
}

fn refuse(detail: String) -> JsValue {
    throw(fieldglass::Error::invalid_option(detail))
}
