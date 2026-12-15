//! Pure `#![no_std] + alloc` zero-dependency raw LZ4 block compressor & decompressor.
//!
//! Bit-compatible with the standard LZ4 raw block format used by Linux EROFS
//! (`Z_EROFS_COMPRESSION_LZ4` / `BIG_PCLUSTER`). Heap-allocates its 16 KiB hash table so
//! bare-metal RISC-V PIE user stacks (`16 KiB`) remain untouched.

use alloc::vec;
use alloc::vec::Vec;

use crate::OciError;

const MIN_MATCH: usize = 4;
const LAST_LITERALS: usize = 5;
const MFLIMIT: usize = 12;
const MAX_DISTANCE: usize = 0xFFFF;
const HASH_LOG: usize = 12;
const HASH_SIZE: usize = 1 << HASH_LOG;

#[inline]
fn read_u32_le(src: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes([src[pos], src[pos + 1], src[pos + 2], src[pos + 3]])
}

#[inline]
fn hash4(val: u32) -> usize {
    ((val.wrapping_mul(2654435761)) >> (32 - HASH_LOG)) as usize
}

fn emit_length_ext(out: &mut Vec<u8>, mut rem: usize) {
    while rem >= 255 {
        out.push(255);
        rem -= 255;
    }
    out.push(rem as u8);
}

fn emit_literals_only(out: &mut Vec<u8>, lits: &[u8]) {
    let lit_len = lits.len();
    let token_hi = lit_len.min(15) as u8;
    out.push(token_hi << 4);
    if lit_len >= 15 {
        emit_length_ext(out, lit_len - 15);
    }
    out.extend_from_slice(lits);
}

/// Compress `input` into a standard raw LZ4 block.
pub fn compress_block(input: &[u8]) -> Vec<u8> {
    if input.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(input.len() + (input.len() / 255) + 16);
    if input.len() < MFLIMIT + 1 {
        emit_literals_only(&mut out, input);
        return out;
    }

    // Heap-allocated 16 KiB hash table (`u32::MAX` = empty slot) to preserve 16 KiB PIE stack.
    let mut dict = vec![u32::MAX; HASH_SIZE];
    let mut anchor = 0usize;
    let mut ip = 0usize;
    let match_limit = input.len() - LAST_LITERALS;
    let mf_limit = input.len() - MFLIMIT;

    while ip <= mf_limit {
        let seq = read_u32_le(input, ip);
        let h = hash4(seq);
        let cand = dict[h] as usize;
        dict[h] = ip as u32;

        if cand < ip && (ip - cand) <= MAX_DISTANCE && read_u32_le(input, cand) == seq {
            // Extend match forward up to `match_limit`.
            let mut match_len = MIN_MATCH;
            while ip + match_len < match_limit
                && input[cand + match_len] == input[ip + match_len]
            {
                match_len += 1;
            }

            let lit_len = ip - anchor;
            let ml_code = match_len - MIN_MATCH;
            let token = ((lit_len.min(15) as u8) << 4) | (ml_code.min(15) as u8);
            out.push(token);
            if lit_len >= 15 {
                emit_length_ext(&mut out, lit_len - 15);
            }
            out.extend_from_slice(&input[anchor..ip]);

            let offset = (ip - cand) as u16;
            out.extend_from_slice(&offset.to_le_bytes());
            if ml_code >= 15 {
                emit_length_ext(&mut out, ml_code - 15);
            }

            ip += match_len;
            anchor = ip;
            if ip <= mf_limit {
                dict[hash4(read_u32_le(input, ip - 2))] = (ip - 2) as u32;
            }
        } else {
            ip += 1 + ((ip - anchor) >> 6);
        }
    }

    emit_literals_only(&mut out, &input[anchor..]);
    out
}

fn read_ext_len(src: &[u8], pos: &mut usize, base: usize) -> Result<usize, OciError> {
    let mut total = base;
    loop {
        let b = *src.get(*pos).ok_or(OciError::CorruptLz4)? as usize;
        *pos += 1;
        total = total.checked_add(b).ok_or(OciError::CorruptLz4)?;
        if b < 255 {
            return Ok(total);
        }
    }
}

/// Decompress a raw LZ4 block `src` into `dst`, returning the exact number of bytes written.
/// Fails closed with [`OciError::CorruptLz4`] on any out-of-bounds offset, truncated stream,
/// or destination overflow.
pub fn decompress_into(src: &[u8], dst: &mut [u8]) -> Result<usize, OciError> {
    if src.is_empty() {
        return Ok(0);
    }
    let mut sp = 0usize;
    let mut dp = 0usize;

    loop {
        let token = *src.get(sp).ok_or(OciError::CorruptLz4)?;
        sp += 1;

        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            lit_len = read_ext_len(src, &mut sp, 15)?;
        }
        let lit_end = sp.checked_add(lit_len).ok_or(OciError::CorruptLz4)?;
        let dst_lit_end = dp.checked_add(lit_len).ok_or(OciError::CorruptLz4)?;
        let lits = src.get(sp..lit_end).ok_or(OciError::CorruptLz4)?;
        dst.get_mut(dp..dst_lit_end)
            .ok_or(OciError::CorruptLz4)?
            .copy_from_slice(lits);
        sp = lit_end;
        dp = dst_lit_end;

        if sp == src.len() {
            return Ok(dp);
        }

        let off_bytes = src.get(sp..sp + 2).ok_or(OciError::CorruptLz4)?;
        sp += 2;
        let offset = u16::from_le_bytes([off_bytes[0], off_bytes[1]]) as usize;
        if offset == 0 || offset > dp {
            return Err(OciError::CorruptLz4);
        }

        let mut match_code = (token & 0x0F) as usize;
        if match_code == 15 {
            match_code = read_ext_len(src, &mut sp, 15)?;
        }
        let match_len = match_code
            .checked_add(MIN_MATCH)
            .ok_or(OciError::CorruptLz4)?;
        let dst_match_end = dp.checked_add(match_len).ok_or(OciError::CorruptLz4)?;
        if dst_match_end > dst.len() {
            return Err(OciError::CorruptLz4);
        }

        if offset >= match_len {
            let src_start = dp - offset;
            dst.copy_within(src_start..src_start + match_len, dp);
            dp = dst_match_end;
        } else {
            // Overlapping RLE match copy (`offset < match_len`).
            for _ in 0..match_len {
                dst[dp] = dst[dp - offset];
                dp += 1;
            }
        }
    }
}

/// Decompress a raw LZ4 block `src` verifying it produces exactly `expected_len` bytes.
pub fn decompress_block(src: &[u8], expected_len: usize) -> Result<Vec<u8>, OciError> {
    let mut out = vec![0u8; expected_len];
    let got = decompress_into(src, &mut out)?;
    if got != expected_len {
        return Err(OciError::CorruptLz4);
    }
    Ok(out)
}
