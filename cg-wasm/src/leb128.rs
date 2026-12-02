//! LEB128 encoders (Wasm core spec 5.2.2, "Integers").
//!
//! Wasm uses unsigned LEB128 for `u32` (indices, sizes, counts) and signed
//! LEB128 for `i32`/`i64` constants and block types. Every encoder emits the
//! shortest form. The spec also accepts padded forms, which this crate never
//! writes, so the bytes of a module are a function of its contents.

/// Appends `v` as unsigned LEB128 (`u32` in the spec).
pub fn write_u32(out: &mut Vec<u8>, v: u32) {
    write_u64(out, u64::from(v));
}

/// Appends `v` as unsigned LEB128 (`u64` in the spec).
pub fn write_u64(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// Appends `v` as signed LEB128 (`i32` in the spec).
pub fn write_i32(out: &mut Vec<u8>, v: i32) {
    write_i64(out, i64::from(v));
}

/// Appends `v` as signed LEB128 (`i64` in the spec; also `s33`, the type
/// index form of a block type).
pub fn write_i64(out: &mut Vec<u8>, mut v: i64) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7; // arithmetic shift keeps the sign
        let sign_bit_set = byte & 0x40 != 0;
        if (v == 0 && !sign_bit_set) || (v == -1 && sign_bit_set) {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// Decodes one unsigned LEB128 `u32` from the front of `bytes`: the value
/// and the number of bytes read. `None` if it is truncated, longer than 5
/// bytes or out of range. For tests and tools that read modules back.
pub fn read_u32(bytes: &[u8]) -> Option<(u32, usize)> {
    let mut v: u64 = 0;
    for (i, &b) in bytes.iter().enumerate().take(5) {
        v |= u64::from(b & 0x7f) << (7 * i);
        if b & 0x80 == 0 {
            return u32::try_from(v).ok().map(|v| (v, i + 1));
        }
    }
    None
}

/// Decodes one signed LEB128 `i64` from the front of `bytes` (at most 10
/// bytes). For tests and tools.
pub fn read_i64(bytes: &[u8]) -> Option<(i64, usize)> {
    let mut v: i64 = 0;
    let mut shift = 0u32;
    for (i, &b) in bytes.iter().enumerate().take(10) {
        v |= i64::from(b & 0x7f) << shift;
        shift += 7;
        if b & 0x80 == 0 {
            if shift < 64 && b & 0x40 != 0 {
                v |= -1i64 << shift;
            }
            return Some((v, i + 1));
        }
    }
    None
}
