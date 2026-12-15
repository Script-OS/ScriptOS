//! Single-pass `#![no_std] + alloc` POSIX USTAR / PAX / GNU tar layer parser & builder
//! with strict streaming security quotas (zip-bomb, path-traversal, and symlink-escape defense).

use alloc::string::String;
use alloc::vec::Vec;

use crate::OciError;

/// Security quotas enforced continuously while streaming an untrusted OCI tar layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IngestQuota {
    /// Maximum cumulative regular-file payload bytes across all layers.
    pub max_total_bytes: u64,
    /// Maximum byte size of a single regular file.
    pub max_file_bytes: usize,
    /// Maximum total entries (inodes) allowed in the stitched tree.
    pub max_inodes: usize,
    /// Maximum canonical relative path byte length (excluding leading `/`).
    pub max_path_len: usize,
    /// Maximum symlink target byte length.
    pub max_symlink_len: usize,
}

impl Default for IngestQuota {
    fn default() -> Self {
        Self {
            max_total_bytes: 64 * 1024 * 1024,
            max_file_bytes: 16 * 1024 * 1024,
            max_inodes: 4096,
            max_path_len: 255,
            max_symlink_len: 255,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TarEntryKind<'a> {
    Regular(&'a [u8]),
    Directory,
    Symlink(String),
    HardLink(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TarEntry<'a> {
    /// Canonical relative path inside rootfs (e.g. `"usr/bin/busybox"` or `""` for root `"."`/`"/"`).
    pub rel_path: String,
    pub mode: u16,
    pub mtime: u64,
    pub kind: TarEntryKind<'a>,
}

/// Normalize a tar member path to a clean relative path without leading `/` or `./`.
/// Rejects NUL bytes, `..` traversal components, and paths exceeding `max_path_len`.
pub fn normalize_tar_path(raw: &str, max_path_len: usize) -> Result<String, OciError> {
    if raw.as_bytes().contains(&0) {
        return Err(OciError::UnsafePath);
    }
    let mut parts: Vec<&str> = Vec::new();
    for comp in raw.split('/') {
        if comp.is_empty() || comp == "." {
            continue;
        }
        if comp == ".." {
            return Err(OciError::UnsafePath);
        }
        parts.push(comp);
    }
    let joined = parts.join("/");
    if joined.len() > max_path_len {
        return Err(OciError::QuotaExceeded("path length"));
    }
    Ok(joined)
}

fn trim_tar_field(field: &[u8]) -> &[u8] {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    let mut slice = &field[..end];
    while let Some((&last, rest)) = slice.split_last() {
        if last == b' ' {
            slice = rest;
        } else {
            break;
        }
    }
    slice
}

fn parse_octal_or_base256(field: &[u8]) -> Result<u64, OciError> {
    if field.is_empty() {
        return Ok(0);
    }
    // GNU base-256 positive integer encoding (MSB set).
    if (field[0] & 0x80) != 0 {
        if (field[0] & 0x40) != 0 {
            return Err(OciError::MalformedTar);
        }
        let mut v = u64::from(field[0] & 0x7F);
        for &b in &field[1..] {
            v = v
                .checked_shl(8)
                .and_then(|x| x.checked_add(u64::from(b)))
                .ok_or(OciError::MalformedTar)?;
        }
        return Ok(v);
    }
    let trimmed = trim_tar_field(field);
    let mut start = 0usize;
    while start < trimmed.len() && trimmed[start] == b' ' {
        start += 1;
    }
    let digits = &trimmed[start..];
    if digits.is_empty() {
        return Ok(0);
    }
    let mut val = 0u64;
    for &b in digits {
        if !(b'0'..=b'7').contains(&b) {
            return Err(OciError::MalformedTar);
        }
        val = val
            .checked_mul(8)
            .and_then(|x| x.checked_add(u64::from(b - b'0')))
            .ok_or(OciError::MalformedTar)?;
    }
    Ok(val)
}

fn verify_header_checksum(hdr: &[u8; 512]) -> Result<(), OciError> {
    let expected = parse_octal_or_base256(&hdr[148..156])?;
    let mut unsigned_sum = 0u64;
    let mut signed_sum = 0i64;
    for (idx, &b) in hdr.iter().enumerate() {
        let eff = if (148..156).contains(&idx) { b' ' } else { b };
        unsigned_sum += u64::from(eff);
        signed_sum += i64::from(eff as i8);
    }
    if unsigned_sum == expected || (signed_sum >= 0 && signed_sum as u64 == expected) {
        Ok(())
    } else {
        Err(OciError::MalformedTar)
    }
}

fn parse_pax_records(
    raw: &[u8],
    pax_path: &mut Option<String>,
    pax_link: &mut Option<String>,
    pax_size: &mut Option<u64>,
) -> Result<(), OciError> {
    let mut pos = 0usize;
    while pos < raw.len() {
        let rest = &raw[pos..];
        let sp = rest.iter().position(|&b| b == b' ').ok_or(OciError::MalformedTar)?;
        let len_str = core::str::from_utf8(&rest[..sp]).map_err(|_| OciError::MalformedTar)?;
        let rec_len: usize = len_str.parse().map_err(|_| OciError::MalformedTar)?;
        if rec_len <= sp + 1 || pos + rec_len > raw.len() {
            return Err(OciError::MalformedTar);
        }
        let kv_end = pos + rec_len - 1;
        if raw[kv_end] != b'\n' {
            return Err(OciError::MalformedTar);
        }
        let kv = core::str::from_utf8(&raw[pos + sp + 1..kv_end])
            .map_err(|_| OciError::MalformedTar)?;
        if let Some((k, v)) = kv.split_once('=') {
            match k {
                "path" => *pax_path = Some(String::from(v)),
                "linkpath" => *pax_link = Some(String::from(v)),
                "size" => {
                    *pax_size = Some(v.parse::<u64>().map_err(|_| OciError::MalformedTar)?);
                }
                _ => {}
            }
        }
        pos += rec_len;
    }
    Ok(())
}

/// Stream a single uncompressed OCI `tar` layer in one pass without copying file payloads.
pub fn parse_tar_layer<'a>(
    tar_bytes: &'a [u8],
    quota: &IngestQuota,
    cumulative_bytes: &mut u64,
    mut on_entry: impl FnMut(TarEntry<'a>) -> Result<(), OciError>,
) -> Result<(), OciError> {
    let mut pos = 0usize;
    let mut pax_path: Option<String> = None;
    let mut pax_link: Option<String> = None;
    let mut pax_size: Option<u64> = None;
    let mut gnu_longname: Option<String> = None;
    let mut gnu_longlink: Option<String> = None;

    while pos + 512 <= tar_bytes.len() {
        let hdr: &[u8; 512] = tar_bytes[pos..pos + 512].try_into().unwrap();
        pos += 512;

        if hdr.iter().all(|&b| b == 0) {
            break;
        }
        verify_header_checksum(hdr)?;

        let typeflag = hdr[156];
        let hdr_size = parse_octal_or_base256(&hdr[124..136])?;
        let data_size_u64 = pax_size.take().unwrap_or(hdr_size);
        let data_size = usize::try_from(data_size_u64).map_err(|_| OciError::MalformedTar)?;
        let padded = (data_size.checked_add(511).ok_or(OciError::MalformedTar)?) & !511;
        let payload = tar_bytes
            .get(pos..pos + data_size)
            .ok_or(OciError::MalformedTar)?;
        if pos.checked_add(padded).is_none_or(|end| end > tar_bytes.len()) {
            return Err(OciError::MalformedTar);
        }
        pos += padded;

        match typeflag {
            b'x' => {
                parse_pax_records(payload, &mut pax_path, &mut pax_link, &mut pax_size)?;
                continue;
            }
            b'g' => {
                let mut ignore_p = None;
                let mut ignore_l = None;
                let mut ignore_s = None;
                parse_pax_records(payload, &mut ignore_p, &mut ignore_l, &mut ignore_s)?;
                continue;
            }
            b'L' => {
                let raw_s = trim_tar_field(payload);
                let s = core::str::from_utf8(raw_s).map_err(|_| OciError::MalformedTar)?;
                gnu_longname = Some(String::from(s));
                continue;
            }
            b'K' => {
                let raw_s = trim_tar_field(payload);
                let s = core::str::from_utf8(raw_s).map_err(|_| OciError::MalformedTar)?;
                gnu_longlink = Some(String::from(s));
                continue;
            }
            _ => {}
        }

        let raw_path = if let Some(p) = pax_path.take().or_else(|| gnu_longname.take()) {
            p
        } else {
            let name_b = trim_tar_field(&hdr[0..100]);
            let prefix_b = trim_tar_field(&hdr[345..500]);
            let name_s = core::str::from_utf8(name_b).map_err(|_| OciError::MalformedTar)?;
            let prefix_s = core::str::from_utf8(prefix_b).map_err(|_| OciError::MalformedTar)?;
            if prefix_s.is_empty() {
                String::from(name_s)
            } else {
                alloc::format!("{prefix_s}/{name_s}")
            }
        };

        let raw_link = if let Some(l) = pax_link.take().or_else(|| gnu_longlink.take()) {
            l
        } else {
            let link_b = trim_tar_field(&hdr[157..257]);
            String::from(core::str::from_utf8(link_b).map_err(|_| OciError::MalformedTar)?)
        };

        let rel_path = normalize_tar_path(&raw_path, quota.max_path_len)?;
        let mode = (parse_octal_or_base256(&hdr[100..108])? & 0o7777) as u16;
        let mtime = parse_octal_or_base256(&hdr[136..148])?;

        let kind = match typeflag {
            0 | b'0' | b'7' => {
                if raw_path.ends_with('/') && data_size == 0 {
                    TarEntryKind::Directory
                } else {
                    if data_size > quota.max_file_bytes {
                        return Err(OciError::QuotaExceeded("single file bytes"));
                    }
                    *cumulative_bytes = cumulative_bytes
                        .checked_add(data_size as u64)
                        .ok_or(OciError::QuotaExceeded("total layer bytes"))?;
                    if *cumulative_bytes > quota.max_total_bytes {
                        return Err(OciError::QuotaExceeded("total layer bytes"));
                    }
                    TarEntryKind::Regular(payload)
                }
            }
            b'5' => TarEntryKind::Directory,
            b'2' => {
                if raw_link.is_empty() || raw_link.as_bytes().contains(&0) {
                    return Err(OciError::UnsafePath);
                }
                if raw_link.len() > quota.max_symlink_len {
                    return Err(OciError::QuotaExceeded("symlink target length"));
                }
                TarEntryKind::Symlink(raw_link)
            }
            b'1' => {
                let target_norm = normalize_tar_path(&raw_link, quota.max_path_len)?;
                if target_norm.is_empty() {
                    return Err(OciError::UnsafePath);
                }
                TarEntryKind::HardLink(target_norm)
            }
            // Skip character/block/fifo special devices in read-only OCI rootfs safely.
            b'3' | b'4' | b'6' => continue,
            _ => continue,
        };

        on_entry(TarEntry {
            rel_path,
            mode: if mode == 0 {
                match kind {
                    TarEntryKind::Directory => 0o755,
                    TarEntryKind::Symlink(_) => 0o777,
                    _ => 0o644,
                }
            } else {
                mode
            },
            mtime,
            kind,
        })?;
    }

    if pos != tar_bytes.len() && !tar_bytes[pos..].iter().all(|&b| b == 0) {
        // If trailing bytes are non-zero and couldn't form a 512B header, reject truncated stream.
        if tar_bytes.len() - pos < 512 {
            return Err(OciError::MalformedTar);
        }
    }
    Ok(())
}

/// Deterministic POSIX USTAR tar builder for unit tests and ScriptOS layer packaging tools.
#[derive(Default)]
pub struct TarBuilder {
    buf: Vec<u8>,
}

impl TarBuilder {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    fn write_octal(dst: &mut [u8], val: u64) {
        let digits = dst.len() - 1;
        dst[digits] = 0;
        let mut v = val;
        for i in (0..digits).rev() {
            dst[i] = b'0' + ((v & 7) as u8);
            v >>= 3;
        }
    }

    fn append_raw_entry(
        &mut self,
        path: &str,
        mode: u16,
        mtime: u64,
        typeflag: u8,
        linkname: &str,
        payload: &[u8],
    ) {
        let mut hdr = [0u8; 512];
        let pb = path.as_bytes();
        let copy_n = pb.len().min(100);
        hdr[..copy_n].copy_from_slice(&pb[..copy_n]);
        Self::write_octal(&mut hdr[100..108], u64::from(mode));
        Self::write_octal(&mut hdr[108..116], 0);
        Self::write_octal(&mut hdr[116..124], 0);
        Self::write_octal(&mut hdr[124..136], payload.len() as u64);
        Self::write_octal(&mut hdr[136..148], mtime);
        hdr[148..156].fill(b' ');
        hdr[156] = typeflag;
        let lb = linkname.as_bytes();
        let copy_l = lb.len().min(100);
        hdr[157..157 + copy_l].copy_from_slice(&lb[..copy_l]);
        hdr[257..263].copy_from_slice(b"ustar\0");
        hdr[263..265].copy_from_slice(b"00");

        let sum: u64 = hdr.iter().map(|&b| u64::from(b)).sum();
        Self::write_octal(&mut hdr[148..155], sum);
        hdr[155] = b' ';

        self.buf.extend_from_slice(&hdr);
        if !payload.is_empty() {
            self.buf.extend_from_slice(payload);
            let rem = payload.len() % 512;
            if rem != 0 {
                let pad = 512 - rem;
                self.buf.resize(self.buf.len() + pad, 0);
            }
        }
    }

    pub fn add_dir(&mut self, path: &str, mode: u16) -> &mut Self {
        self.append_raw_entry(path, mode, 0, b'5', "", &[]);
        self
    }

    pub fn add_file(&mut self, path: &str, mode: u16, data: &[u8]) -> &mut Self {
        self.append_raw_entry(path, mode, 0, b'0', "", data);
        self
    }

    pub fn add_symlink(&mut self, path: &str, target: &str) -> &mut Self {
        self.append_raw_entry(path, 0o777, 0, b'2', target, &[]);
        self
    }

    pub fn add_hardlink(&mut self, path: &str, target: &str) -> &mut Self {
        self.append_raw_entry(path, 0o644, 0, b'1', target, &[]);
        self
    }

    pub fn add_whiteout(&mut self, dir: &str, target_name: &str) -> &mut Self {
        let p = if dir.is_empty() {
            alloc::format!(".wh.{target_name}")
        } else {
            alloc::format!("{dir}/.wh.{target_name}")
        };
        self.add_file(&p, 0o600, &[])
    }

    pub fn add_opaque_whiteout(&mut self, dir: &str) -> &mut Self {
        let p = if dir.is_empty() {
            String::from(".wh..wh..opq")
        } else {
            alloc::format!("{dir}/.wh..wh..opq")
        };
        self.add_file(&p, 0o600, &[])
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.buf.resize(self.buf.len() + 1024, 0);
        self.buf
    }
}
