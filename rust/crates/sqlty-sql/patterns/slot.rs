const fn slot(word: &[u8], seed: u32, size: usize) -> usize {
    let mut hash = seed;
    let mut left = word;
    while let Some((byte, rest)) = left.split_first() {
        hash = (hash ^ (*byte | 0x20) as u32).wrapping_mul(0x0100_0193);
        left = rest;
    }
    (hash ^ (hash >> 15)) as usize & (size - 1)
}
