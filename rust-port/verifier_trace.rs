//! Rust | browser.exe | Windows x64 | Yandex 26.11.2.1267
use std::ffi::c_void;

#[link(name = "kernel32")]
extern "system" {
    fn RtlCaptureStackBackTrace(
        skip: u32,
        count: u32,
        frames: *mut *mut c_void,
        hash: *mut u32,
    ) -> u16;
}

/// RVA 0xaa800, called with 250 frame slots by RVA 0xab7ae.
/// Only the returned prefix contains addresses from this capture.
#[inline(never)]
pub fn capture_verifier_trace(frames: &mut [*mut c_void; 250]) -> usize {
    // The Windows routine writes at most count pointers and accepts a null hash.
    unsafe {
        RtlCaptureStackBackTrace(0, frames.len() as u32, frames.as_mut_ptr(), std::ptr::null_mut())
            as usize
    }
}

#[test]
fn captures_live_windows_frames() {
    let mut frames = [std::ptr::null_mut(); 250];
    let count = capture_verifier_trace(&mut frames);
    assert!((1..=frames.len()).contains(&count));
    assert!(frames[..count].iter().all(|frame| !frame.is_null()));
}
