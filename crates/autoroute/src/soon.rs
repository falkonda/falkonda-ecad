//! Tells the processor what will be read soon. The maps of large boards are far larger than its nearest memory, so most of the
//! time of a search is spent waiting for them otherwise.
#![allow(unsafe_code)]

/// The place of a list will be read soon. Changes nothing but the speed.
#[inline(always)]
pub fn soon<T>(list: &[T], i: usize) {
    #[cfg(target_arch = "x86_64")]
    if let Some(place) = list.get(i) {
        use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
        // Safe, as this is a place of the list, and nothing is read or written that the program could see.
        unsafe { _mm_prefetch::<_MM_HINT_T0>(std::ptr::from_ref(place).cast()) };
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = (list, i);
}
