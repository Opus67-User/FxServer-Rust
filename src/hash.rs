pub(crate) fn rage_hash(bytes: impl IntoIterator<Item = u8>) -> u32 {
    let mut hash = 0_u32;
    for byte in bytes {
        hash = hash.wrapping_add(byte as i8 as u32);
        hash = hash.wrapping_mul(1025);
        hash ^= hash >> 6;
    }
    hash = hash.wrapping_mul(9);
    hash ^= hash >> 11;
    hash.wrapping_mul(32769)
}
