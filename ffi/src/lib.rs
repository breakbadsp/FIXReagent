//! All foreign memory access stays here. The engine forbids unsafe code.
mod request;
use engine::{Input, Profile, Version};
use serde_json::{Value, json};
use std::ffi::{CString, c_char};
use std::panic::catch_unwind;

#[unsafe(no_mangle)]
pub extern "C" fn fixreagent_abi() -> u32 {
    1
}

fn result(call: impl FnOnce() -> Result<Value, String> + std::panic::UnwindSafe) -> *mut c_char {
    let text = catch_unwind(|| match call() {
        Ok(value) => json!({"ok":value}).to_string(),
        Err(error) => json!({"error":error}).to_string(),
    })
    .unwrap_or_else(|_| r#"{"error":"internal panic"}"#.into());
    CString::new(text).map_or(std::ptr::null_mut(), CString::into_raw)
}

unsafe fn input<'a>(ptr: *const u8, length: usize) -> Result<&'a [u8], String> {
    if ptr.is_null() || length > isize::MAX as usize {
        return Err("Invalid input buffer".into());
    }
    // SAFETY: the C caller guarantees the range stays readable for the call.
    Ok(unsafe { std::slice::from_raw_parts(ptr, length) })
}

/// # Safety
/// The caller must keep length bytes readable at ptr until return.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fixreagent_run(ptr: *const u8, length: usize) -> *mut c_char {
    result(|| request::execute(unsafe { input(ptr, length)? }))
}

/// # Safety
/// The caller must keep length bytes readable at ptr until return.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fixreagent_validate(
    version: u32,
    ptr: *const u8,
    length: usize,
) -> *mut c_char {
    result(|| {
        let version = match version {
            42 => Version::Fix42,
            43 => Version::Fix43,
            44 => Version::Fix44,
            _ => return Err("Expected 42, 43 or 44".into()),
        };
        let frame = Input::wire(unsafe { input(ptr, length)? });
        let analysis = Profile::standard(version).validate(frame);
        Ok(json!({"outcome":analysis.outcome(),"findings":analysis.findings}))
    })
}

/// # Safety
/// Pass null or an unmodified, live result from this library exactly once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fixreagent_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) });
    }
}
