//! A minimal C ABI for WebAssembly hosts (no wasm-bindgen needed):
//!
//! ```js
//! const { instance } = await WebAssembly.instantiate(bytes);
//! const { memory, oxidot_alloc, oxidot_render, oxidot_free } = instance.exports;
//! const src = new TextEncoder().encode("digraph { a -> b }");
//! const ptr = oxidot_alloc(src.length);
//! new Uint8Array(memory.buffer, ptr, src.length).set(src);
//! const packed = oxidot_render(ptr, src.length); // BigInt: (ptr << 32) | len
//! const out = Number(packed >> 32n), len = Number(packed & 0xffffffffn);
//! const svg = new TextDecoder().decode(new Uint8Array(memory.buffer, out, len));
//! oxidot_free(out, len); oxidot_free(ptr, src.length);
//! ```
//! Errors are returned as text starting with "Error:".

/// Allocates `len` bytes for the host to write input into.
#[unsafe(no_mangle)]
pub extern "C" fn oxidot_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// Frees a buffer from `oxidot_alloc` or `oxidot_render`.
///
/// # Safety
/// `ptr`/`len` must come from one of those functions and be freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn oxidot_free(ptr: *mut u8, len: usize) {
    unsafe { drop(Vec::from_raw_parts(ptr, 0, len.max(1))) };
}

/// Renders DOT source to SVG. Returns `(ptr << 32) | len` of the output buffer.
///
/// # Safety
/// `ptr`/`len` must describe a readable buffer of UTF-8 (lossy) bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn oxidot_render(ptr: *const u8, len: usize) -> u64 {
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    let src = String::from_utf8_lossy(bytes);
    let out = match crate::render_svg(&src) {
        Ok(svg) => svg,
        Err(e) => format!("Error: {e}"),
    };
    let mut v = out.into_bytes();
    v.shrink_to_fit();
    let (p, l) = (v.as_mut_ptr(), v.len());
    std::mem::forget(v);
    ((p as u64) << 32) | l as u64
}
