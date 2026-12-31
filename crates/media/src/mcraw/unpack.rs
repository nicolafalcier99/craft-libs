//! The two ways MCRAW packs a frame, and their writers. Changed from `motioncam-decoder` (Apache-2.0, see the
//! module above).
//!
//! **Current** (compression 7): a 16-byte head (stored width, stored height, where the list of block widths is, where
//! the list of block bases is), then for every four rows and 64 columns four blocks of 64 values, one per place of
//! the 2 x 2 filter. A block of width `b` holds 64 values of `b` bits (some widths round up), laid out eight at a
//! time across eight neighbouring bytes. The two lists are themselves packed the same way, each block behind a
//! 2-byte head: width (4 bits) and base (12 bits).
//!
//! **Legacy** (compression 6): for every row and 32 columns two blocks of 16 values (even columns, then odd), each
//! behind the same 2-byte head, its values packed most significant bit first.

/// The `compressionType` of the current packing.
pub(super) const CURRENT: u64 = 7;
/// The `compressionType` of the legacy packing.
pub(super) const LEGACY: u64 = 6;

const BLOCK: usize = 64;
const LEGACY_BLOCK: usize = 16;

/// The bytes a current block of width `bits` takes.
fn block_bytes(bits: u16) -> Option<usize> {
    Some(match bits {
        0..=6 => usize::from(bits) * 8,
        7 | 8 => 64,
        9 | 10 => 80,
        11..=16 => 128,
        _ => return None,
    })
}

/// The values of one current block; `data` is exactly its bytes.
fn unpack_block(bits: u16, data: &[u8]) -> Option<[u16; BLOCK]> {
    if data.len() != block_bytes(bits)? {
        return None;
    }
    let mut out = [0u16; BLOCK];
    // byte `lane` of the eight-byte group `group`
    let p = |group: usize, lane: usize| u16::from(data.get(group * 8 + lane).copied().unwrap_or(0));
    for (i, value) in out.iter_mut().enumerate() {
        let (k, j) = (i / 8, i % 8);
        *value = match bits {
            0 => 0,
            1 => (p(0, j) >> k) & 1,
            2 => (p(i / 32, j) >> ((k % 4) * 2)) & 3,
            3 => match k {
                0 | 1 => (p(0, j) >> (3 * k)) & 7,
                2 => ((p(0, j) >> 6) & 3) | (((p(2, j) >> 6) & 1) << 2),
                3 | 4 => (p(1, j) >> (3 * (k - 3))) & 7,
                5 => ((p(1, j) >> 6) & 3) | (((p(2, j) >> 7) & 1) << 2),
                _ => (p(2, j) >> (3 * (k - 6))) & 7,
            },
            4 => (p(i / 16, j) >> ((k % 2) * 4)) & 15,
            5 => match k {
                0..=4 => p(k, j) & 31,
                5 => ((p(0, j) >> 5) & 7) | (((p(3, j) >> 5) & 3) << 3),
                6 => ((p(1, j) >> 5) & 7) | (((p(4, j) >> 5) & 3) << 3),
                _ => ((p(2, j) >> 5) & 7) | (((p(3, j) >> 7) & 1) << 3) | (((p(4, j) >> 7) & 1) << 4),
            },
            6 => match k {
                0..=5 => p(k, j) & 63,
                6 => ((p(0, j) >> 6) & 3) | (((p(1, j) >> 6) & 3) << 2) | (((p(2, j) >> 6) & 3) << 4),
                _ => ((p(3, j) >> 6) & 3) | (((p(4, j) >> 6) & 3) << 2) | (((p(5, j) >> 6) & 3) << 4),
            },
            7 | 8 => p(k, j),
            9 | 10 => {
                // four low bytes and one byte of their top two bits, twice
                let half = k / 4;
                p(half * 5 + k % 4, j) | (((p(half * 5 + 4, j) >> ((k % 4) * 2)) & 3) << 8)
            }
            _ => data.get(i * 2..i * 2 + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]])),
        };
    }
    Some(out)
}

/// The bytes of a current block holding `values`, each below `1 << bits`.
pub(super) fn pack_block(bits: u16, values: &[u16; BLOCK]) -> Vec<u8> {
    let mut data = vec![0u8; block_bytes(bits).unwrap_or(0)];
    let mut set = |group: usize, lane: usize, shift: usize, value: u16| {
        if let Some(b) = data.get_mut(group * 8 + lane) {
            *b |= (value << shift) as u8;
        }
    };
    for (i, &v) in values.iter().enumerate() {
        let (k, j) = (i / 8, i % 8);
        match bits {
            0 => {}
            1 => set(0, j, k, v & 1),
            2 => set(i / 32, j, (k % 4) * 2, v & 3),
            3 => match k {
                0 | 1 => set(0, j, 3 * k, v & 7),
                2 => {
                    set(0, j, 6, v & 3);
                    set(2, j, 6, (v >> 2) & 1);
                }
                3 | 4 => set(1, j, 3 * (k - 3), v & 7),
                5 => {
                    set(1, j, 6, v & 3);
                    set(2, j, 7, (v >> 2) & 1);
                }
                _ => set(2, j, 3 * (k - 6), v & 7),
            },
            4 => set(i / 16, j, (k % 2) * 4, v & 15),
            5 => match k {
                0..=4 => set(k, j, 0, v & 31),
                5 | 6 => {
                    set(k - 5, j, 5, v & 7);
                    set(k - 2, j, 5, (v >> 3) & 3);
                }
                _ => {
                    set(2, j, 5, v & 7);
                    set(3, j, 7, (v >> 3) & 1);
                    set(4, j, 7, (v >> 4) & 1);
                }
            },
            6 => match k {
                0..=5 => set(k, j, 0, v & 63),
                _ => {
                    for part in 0..3 {
                        set((k - 6) * 3 + part, j, 6, (v >> (2 * part)) & 3);
                    }
                }
            },
            7 | 8 => set(k, j, 0, v & 255),
            9 | 10 => {
                let half = k / 4;
                set(half * 5 + k % 4, j, 0, v & 255);
                set(half * 5 + 4, j, (k % 4) * 2, (v >> 8) & 3);
            }
            _ => {
                let [low, high] = v.to_le_bytes();
                set(i * 2 / 8, i * 2 % 8, 0, u16::from(low));
                set(i * 2 / 8, i * 2 % 8 + 1, 0, u16::from(high));
            }
        }
    }
    data
}

/// `width, base` of a block's 2-byte head.
fn head(b: &[u8]) -> Option<(u16, u16)> {
    let (&a, &b) = (b.first()?, b.get(1)?);
    Some((u16::from(a >> 4), (u16::from(a & 0x0f) << 8) | u16::from(b)))
}

fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    let b = data.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_le_bytes(b.try_into().ok()?)).ok()
}

/// One of the two lists of the current packing, which must hold `needed` values (rounded up to whole blocks).
fn list(data: &[u8], at: usize, needed: usize) -> Option<Vec<u16>> {
    let count = u32_at(data, at)?;
    if count < needed || count > needed.checked_add(BLOCK - 1)? {
        return None;
    }
    let mut at = at.checked_add(4)?;
    let mut out = Vec::with_capacity(count.div_ceil(BLOCK) * BLOCK);
    while out.len() < count {
        let (bits, base) = head(data.get(at..)?)?;
        at += 2;
        let end = at.checked_add(block_bytes(bits)?)?;
        out.extend(unpack_block(bits, data.get(at..end)?)?.map(|v| v.wrapping_add(base)));
        at = end;
    }
    Some(out)
}

/// The `width * height` samples of a current frame, `None` when `data` does not hold them.
pub(super) fn current(data: &[u8], width: usize, height: usize) -> Option<Vec<u16>> {
    let (stored_width, stored_height) = (u32_at(data, 0)?, u32_at(data, 4)?);
    let fits = |stored: usize, size: usize, step: usize| stored.is_multiple_of(step) && stored >= size && stored - size < step;
    if !fits(stored_width, width, BLOCK) || !fits(stored_height, height, 4) {
        return None;
    }
    let needed = stored_width / BLOCK * (stored_height / 4) * 4;
    let widths = list(data, u32_at(data, 8)?, needed)?;
    let bases = list(data, u32_at(data, 12)?, needed)?;
    let mut blocks = widths.iter().zip(&bases);
    let mut out = vec![0u16; width.checked_mul(height)?];
    let mut at = 16usize;
    for y in (0..stored_height).step_by(4) {
        for x in (0..stored_width).step_by(BLOCK) {
            // the four places of the 2 x 2 filter
            for place in 0..4 {
                let (&bits, &base) = blocks.next()?;
                let end = at.checked_add(block_bytes(bits)?)?;
                let values = unpack_block(bits, data.get(at..end)?)?;
                at = end;
                for (i, &v) in values.iter().enumerate() {
                    // the first 32 values are the upper pair of rows, the rest the lower
                    let (row, col) = (y + place / 2 + (i / 32) * 2, x + (i % 32) * 2 + place % 2);
                    if row < height && col < width {
                        *out.get_mut(row * width + col)? = v.wrapping_add(base);
                    }
                }
            }
        }
    }
    Some(out)
}

/// The bytes a legacy block of width `bits` takes: above 10 bits, values are stored in 16.
fn legacy_width(bits: u16) -> usize {
    if bits <= 10 { usize::from(bits) } else { 16 }
}

/// The `width * height` samples of a legacy frame, `None` when `data` does not hold them.
pub(super) fn legacy(data: &[u8], width: usize, height: usize) -> Option<Vec<u16>> {
    let padded = width.div_ceil(2 * LEGACY_BLOCK).checked_mul(2 * LEGACY_BLOCK)?;
    let mut out = vec![0u16; width.checked_mul(height)?];
    let mut at = 0usize;
    for row in out.chunks_exact_mut(width.max(1)) {
        for x in (0..padded).step_by(2 * LEGACY_BLOCK) {
            for column in 0..2 {
                let (bits, base) = head(data.get(at..)?)?;
                at += 2;
                let bits = legacy_width(bits);
                let block = data.get(at..at + bits * 2)?;
                at += bits * 2;
                let mut stream = block.iter();
                let (mut held, mut have) = (0u32, 0usize);
                for i in 0..LEGACY_BLOCK {
                    while have < bits {
                        held = (held << 8) | u32::from(*stream.next()?);
                        have += 8;
                    }
                    have -= bits;
                    let v = ((held >> have) & ((1u32 << bits) - 1)) as u16;
                    if let Some(sample) = row.get_mut(x + i * 2 + column) {
                        *sample = v.wrapping_add(base);
                    }
                }
            }
        }
    }
    Some(out)
}

/// The block base and width for `values`: the base fits a 2-byte head.
fn base_and_bits(values: &[u16]) -> (u16, u16) {
    let base = values.iter().copied().min().unwrap_or(0).min(0x0fff);
    let span = values.iter().copied().max().unwrap_or(0) - base;
    (base, (u16::BITS - span.leading_zeros()) as u16)
}

/// A block behind its 2-byte head. A width of 16 does not fit the head's 4 bits and is written as 15, which is
/// stored the same way.
fn headed(bits: u16, base: u16, block: Vec<u8>, out: &mut Vec<u8>) {
    let [high, low] = base.to_be_bytes();
    out.push(((bits.min(15) as u8) << 4) | (high & 0x0f));
    out.push(low);
    out.extend(block);
}

fn packed_list(values: &[u16], out: &mut Vec<u8>) {
    out.extend((values.len() as u32).to_le_bytes());
    for group in values.chunks(BLOCK) {
        let mut block = [0u16; BLOCK];
        let (base, bits) = base_and_bits(group);
        for (slot, &v) in block.iter_mut().zip(group) {
            *slot = v - base;
        }
        headed(bits, base, pack_block(bits, &block), out);
    }
}

/// `samples` (`width * height` of them) in the current packing.
pub(super) fn pack_current(samples: &[u16], width: usize, height: usize) -> Vec<u8> {
    let (stored_width, stored_height) = (width.div_ceil(BLOCK) * BLOCK, height.div_ceil(4) * 4);
    let mut data = vec![0u8; 16];
    let (mut widths, mut bases) = (Vec::new(), Vec::new());
    for y in (0..stored_height).step_by(4) {
        for x in (0..stored_width).step_by(BLOCK) {
            for place in 0..4 {
                let mut block: [u16; BLOCK] = std::array::from_fn(|i| {
                    let (row, col) = (y + place / 2 + (i / 32) * 2, x + (i % 32) * 2 + place % 2);
                    let (row, col) = (row.min(height.saturating_sub(1)), col.min(width.saturating_sub(1)));
                    samples.get(row * width + col).copied().unwrap_or(0)
                });
                let (base, bits) = base_and_bits(&block);
                block = block.map(|v| v - base);
                widths.push(bits);
                bases.push(base);
                data.extend(pack_block(bits, &block));
            }
        }
    }
    let widths_at = data.len();
    packed_list(&widths, &mut data);
    let bases_at = data.len();
    packed_list(&bases, &mut data);
    for (at, v) in [(0, stored_width), (4, stored_height), (8, widths_at), (12, bases_at)] {
        if let Some(slot) = data.get_mut(at..at + 4) {
            slot.copy_from_slice(&(v as u32).to_le_bytes());
        }
    }
    data
}

/// `samples` (`width * height` of them) in the legacy packing.
pub(super) fn pack_legacy(samples: &[u16], width: usize, height: usize) -> Vec<u8> {
    let padded = width.div_ceil(2 * LEGACY_BLOCK) * 2 * LEGACY_BLOCK;
    let mut data = Vec::new();
    for row in samples.chunks_exact(width.max(1)).take(height) {
        for x in (0..padded).step_by(2 * LEGACY_BLOCK) {
            for column in 0..2 {
                let values: [u16; LEGACY_BLOCK] = std::array::from_fn(|i| row.get(x + i * 2 + column).or(row.last()).copied().unwrap_or(0));
                let (base, bits) = base_and_bits(&values);
                let stored = legacy_width(bits);
                let mut block = Vec::with_capacity(stored * 2);
                let (mut held, mut have) = (0u32, 0usize);
                for v in values {
                    held = (held << stored) | u32::from(v - base);
                    have += stored;
                    while have >= 8 {
                        have -= 8;
                        block.push((held >> have) as u8);
                    }
                }
                headed(bits, base, block, &mut data);
            }
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_block_width_gives_its_values_back() {
        for bits in 0..=16u16 {
            let top = if bits == 0 { 0 } else { u16::MAX >> (16 - bits) };
            // values that differ between lanes and groups, the largest and the smallest among them
            let values: [u16; BLOCK] = std::array::from_fn(|i| if i % 9 == 0 { top } else { (i as u16).wrapping_mul(2467) & top });
            let packed = pack_block(bits, &values);
            assert_eq!(unpack_block(bits, &packed), Some(values), "width {bits}");
        }
        assert_eq!(unpack_block(17, &[]), None);
    }

    /// Bytes written by hand from the description of the legacy packing: heads say width and base, values are read
    /// most significant bit first.
    #[test]
    fn legacy_values_are_read_high_bit_first() {
        let mut data = vec![0x40, 100];
        data.extend([0x12, 0, 0, 0, 0, 0, 0, 0]);
        data.extend([0x10, 7]);
        data.extend([0x80, 0x01]);
        let out = legacy(&data, 32, 1).expect("one row");
        assert_eq!(out.get(..5), Some(&[101, 8, 102, 7, 100][..]));
        assert_eq!(out.last(), Some(&8));
        assert_eq!(legacy(&data[..data.len() - 1], 32, 1), None);
    }
}
