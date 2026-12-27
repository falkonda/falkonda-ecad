//! The kernel that reads STEP files calls `sincos` of the C library, which only some systems have.

#![allow(unsafe_code)]

/// Writes the sine and the cosine of `x`.
///
/// # Safety
///
/// Both places must be there to write to.
#[unsafe(no_mangle)]
unsafe extern "C" fn sincos(x: f64, sin: *mut f64, cos: *mut f64) {
    // SAFETY: the caller has room for both.
    unsafe {
        sin.write(x.sin());
        cos.write(x.cos());
    }
}
