//! WebAssembly entry points: `alloc`, `free` and `call`. A request is the UTF-8 JSON of
//! [`fm_papercraft::api::handle`]; the answer comes back as `(pointer << 32) | length`.

#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()) as *mut u8
}

/// # Safety
/// `ptr` and `len` must come from [`alloc`] or [`call`], and be freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn free(ptr: *mut u8, len: usize) {
    drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)) });
}

/// # Safety
/// `ptr` and `len` must describe `len` initialized bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn call(ptr: *const u8, len: usize) -> u64 {
    let req = unsafe { std::slice::from_raw_parts(ptr, len) };
    let out = fm_papercraft::api::handle(req).into_boxed_slice();
    let len = out.len() as u64;
    ((Box::into_raw(out) as *mut u8 as u64) << 32) | len
}
