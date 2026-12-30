//! CENC (AES-128-CTR) media decryption shared by the player/download/plugin runtime.
//!
//! Ported from the upstream hongguo-android `Spade.java` and `Mp4.java`
//! (GPL-3.0-only, see VBox-plugins/plugins/vbox-hongguo/THIRD_PARTY_NOTICES.md).
//! Supports per-sample IVs, constant IVs, subsample encryption and stripping
//! the CENC signalling boxes (`sinf` / `senc` / `saiz` / `saio` / `pssh`)
//! without invoking ffmpeg.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use aes::Aes128;
use base64::Engine as _;
use cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray};
use sha2::{Digest, Sha256};

/// Maximum encrypted input media size accepted by the on-disk decryptor.
pub const MAX_MEDIA_BYTES: u64 = 512 * 1024 * 1024;
const MAX_MOOV_BYTES: u64 = 32 * 1024 * 1024;
const MAX_HEAD_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SAMPLES: usize = 2_000_000;
const CACHE_BUDGET_BYTES: u64 = 2 * 1024 * 1024 * 1024;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn unique_suffix() -> String {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{}-{seq}", std::process::id(), now)
}

/* ---------------- spade_a / decrypt key parsing ---------------- */

fn strncmp0(a: &[u8], b: &[u8]) -> bool {
    let n = a.len().max(b.len());
    for k in 0..n {
        let ca = a.get(k).copied().unwrap_or(0);
        let cb = b.get(k).copied().unwrap_or(0);
        if ca != cb {
            return false;
        }
        if ca == 0 {
            return true;
        }
    }
    true
}

/// Port of `Spade.unwrapV1`: unwrap a base64-decoded spade payload into its 32-char hex key.
fn unwrap_spade_v1(raw: &[u8], flag: i32) -> Option<String> {
    let len = raw.len();
    if len < 3 {
        return None;
    }
    let b5 = (raw[0] ^ raw[1] ^ raw[2]) as i32;
    let tag_len = b5 - 0x30;
    if tag_len < 1 {
        return None;
    }
    let work_len = len as i32 - b5 + 0x2f;
    if work_len < 1 || 1 + work_len as usize > len {
        return None;
    }
    let tag_len = tag_len as usize;
    let work_len = work_len as usize;
    if len < tag_len + 2 {
        return None;
    }
    let mut dest: Vec<u8> = raw[1..1 + work_len].to_vec();

    let b16 = raw[len - tag_len - 2];
    let b14 = raw[len - tag_len - 1];
    let mut tag = vec![0u8; tag_len];
    for i in 0..tag_len {
        tag[i] = b14 ^ b16 ^ raw[i + (len - tag_len)];
    }
    if strncmp0(&tag, b"app_v2") || strncmp0(&tag, b"web_v2") {
        return None;
    }

    let mut cur14: i32 = 0x55;
    let mut cur16: i32 = 0xfa;
    for i in 0..work_len {
        let b6 = dest[i] as i32;
        let pop = (i as u32).count_ones() as i32;
        let mut b3 = b6;
        let mut b7 = cur14;
        if (i & 1) != 0 {
            b3 = cur16;
            b7 = b6;
            cur16 = cur14;
        }
        let c4 = if flag != 0 {
            pop + 0x15
        } else {
            -0x15 - pop
        };
        dest[i] = (c4 + (cur16 ^ b6)) as u8;
        cur14 = b7;
        cur16 = b3;
    }

    let b0 = dest[0] as i32;
    let key_len = if (0x30..=0x39).contains(&b0) {
        b0 - 0x30
    } else if (0x61..=0x7a).contains(&b0) {
        b0 - 0x57
    } else {
        return None;
    };
    let text_len = work_len as i32 - key_len;
    if text_len < 2 {
        return None;
    }
    let mut out = String::with_capacity(text_len as usize - 1);
    for i in 1..text_len as usize {
        out.push(dest[i] as char);
    }
    Some(out)
}

fn decode_base64_flexible(text: &str) -> Option<Vec<u8>> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let std = base64::engine::general_purpose::STANDARD;
    if let Ok(bytes) = std.decode(trimmed) {
        return Some(bytes);
    }
    let normalized: String = trimmed
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            other => other,
        })
        .collect();
    let no_pad = normalized.trim_end_matches('=');
    base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(no_pad)
        .ok()
}

fn parse_hex_key(text: &str) -> Option<[u8; 16]> {
    let bytes = hex::decode(text.trim()).ok()?;
    if bytes.len() != 16 {
        return None;
    }
    let mut key = [0u8; 16];
    key.copy_from_slice(&bytes);
    Some(key)
}

/// Unwrap an upstream `spade_a` base64 payload into the 16-byte CENC content key.
/// Tries both transform directions like the upstream `spadeToKey` helper.
pub fn unwrap_spade_key(spade_b64: &str) -> Result<[u8; 16], String> {
    let raw = decode_base64_flexible(spade_b64).ok_or_else(|| "媒体密钥格式无效".to_string())?;
    if raw.is_empty() || raw.len() > 1024 {
        return Err("媒体密钥格式无效".to_string());
    }
    for flag in [0, 1] {
        if let Some(text) = unwrap_spade_v1(&raw, flag) {
            if let Some(key) = parse_hex_key(&text) {
                return Ok(key);
            }
        }
    }
    Err("媒体密钥格式暂不支持".to_string())
}

/// Parse the SDK `decryptKey` string: base64 of the 16-byte content key
/// (as produced by this plugin), 32-char hex, or an upstream `spade_a` payload.
pub fn parse_decrypt_key(raw: &str) -> Result<[u8; 16], String> {
    let text = raw.trim();
    if text.is_empty() {
        return Err("decryptKey 为空".to_string());
    }
    if text.len() == 32 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        if let Some(key) = parse_hex_key(text) {
            return Ok(key);
        }
    }
    if let Some(bytes) = decode_base64_flexible(text) {
        if bytes.len() == 16 {
            let mut key = [0u8; 16];
            key.copy_from_slice(&bytes);
            return Ok(key);
        }
    }
    if text.contains('+') || text.contains('/') || text.contains('_') || text.contains('-') {
        if let Ok(key) = unwrap_spade_key(text) {
            return Ok(key);
        }
    }
    Err("decryptKey 不是有效的 16 字节 CENC 密钥".to_string())
}

/* ---------------- CENC AES-128-CTR ---------------- */

struct AesCtr128 {
    cipher: Aes128,
    counter: [u8; 16],
    block: [u8; 16],
    pos: usize,
}

impl AesCtr128 {
    fn new(key: &[u8; 16], counter: [u8; 16]) -> Self {
        Self {
            cipher: Aes128::new(GenericArray::from_slice(key)),
            counter,
            block: [0u8; 16],
            pos: 16,
        }
    }

    fn next_block(&mut self) {
        self.block = self.counter;
        let block = GenericArray::from_mut_slice(&mut self.block);
        self.cipher.encrypt_block(block);
        // 128-bit big-endian increment.
        for i in (0..16).rev() {
            self.counter[i] = self.counter[i].wrapping_add(1);
            if self.counter[i] != 0 {
                break;
            }
        }
        self.pos = 0;
    }

    fn apply(&mut self, data: &mut [u8]) {
        for byte in data.iter_mut() {
            if self.pos >= 16 {
                self.next_block();
            }
            *byte ^= self.block[self.pos];
            self.pos += 1;
        }
    }
}

fn iv_to_counter(iv: &[u8]) -> [u8; 16] {
    let mut counter = [0u8; 16];
    let n = iv.len().min(16);
    counter[..n].copy_from_slice(&iv[..n]);
    counter
}

fn ctr_counter(base_iv: &[u8], index: usize) -> [u8; 16] {
    let mut hi = 0u64;
    for byte in base_iv.iter().take(8) {
        hi = (hi << 8) | *byte as u64;
    }
    let sum = hi.wrapping_add(index as u64);
    let mut counter = [0u8; 16];
    counter[..8].copy_from_slice(&sum.to_be_bytes());
    counter
}

fn base_iv_hex_candidates(track: &Track) -> Vec<Vec<u8>> {
    fn push(out: &mut Vec<Vec<u8>>, iv: &[u8]) {
        if iv.is_empty() || out.len() >= 4 {
            return;
        }
        let mut norm = vec![0u8; 8];
        let n = iv.len().min(8);
        norm[..n].copy_from_slice(&iv[..n]);
        if !out.contains(&norm) {
            out.push(norm);
        }
    }
    let mut out: Vec<Vec<u8>> = Vec::new();
    if let Some(iv) = &track.constant_iv {
        push(&mut out, iv);
    }
    if let Some(samples) = &track.ivs {
        for sample in samples {
            if out.len() >= 4 {
                break;
            }
            push(&mut out, &sample.iv);
        }
    }
    out
}

fn counter_for(track: &Track, base_iv: Option<&[u8]>, index: usize) -> Option<[u8; 16]> {
    if let Some(samples) = &track.ivs {
        if index < samples.len() && !samples[index].iv.is_empty() {
            return Some(iv_to_counter(&samples[index].iv));
        }
    }
    base_iv.map(|iv| ctr_counter(iv, index))
}

fn decrypt_sample_bytes(key: &[u8; 16], counter: [u8; 16], sample: &mut [u8], enc: Option<&SampleEnc>) {
    let mut ctr = AesCtr128::new(key, counter);
    let Some(senc) = enc.filter(|s| !s.subsamples.is_empty()) else {
        ctr.apply(sample);
        return;
    };
    let mut offset = 0usize;
    for &(clear, protected) in &senc.subsamples {
        offset = offset.saturating_add(clear as usize);
        let end = offset.saturating_add(protected as usize);
        if offset >= sample.len() || end > sample.len() {
            break;
        }
        ctr.apply(&mut sample[offset..end]);
        offset = end;
    }
}

/* ---------------- ISO BMFF box parsing ---------------- */

const CONTAINERS: [&[u8; 4]; 11] = [
    b"moov", b"trak", b"mdia", b"minf", b"stbl", b"edts", b"dinf", b"udta", b"mvex", b"moof",
    b"traf",
];

fn is_container(kind: &[u8; 4]) -> bool {
    CONTAINERS.iter().any(|k| *k == kind)
}

struct View<'a> {
    bytes: &'a [u8],
    base: u64,
}

impl<'a> View<'a> {
    fn new(bytes: &'a [u8], base: u64) -> Self {
        Self { bytes, base }
    }

    fn whole(bytes: &'a [u8]) -> Self {
        Self::new(bytes, 0)
    }

    fn at(&self, pos: u64) -> u8 {
        if pos < self.base {
            return 0;
        }
        let idx = (pos - self.base) as usize;
        self.bytes.get(idx).copied().unwrap_or(0)
    }

    fn u16(&self, pos: u64) -> u16 {
        ((self.at(pos) as u16) << 8) | self.at(pos.wrapping_add(1)) as u16
    }

    fn u24(&self, pos: u64) -> u32 {
        ((self.at(pos) as u32) << 16)
            | ((self.at(pos.wrapping_add(1)) as u32) << 8)
            | self.at(pos.wrapping_add(2)) as u32
    }

    fn u32(&self, pos: u64) -> u32 {
        ((self.at(pos) as u32) << 24)
            | ((self.at(pos.wrapping_add(1)) as u32) << 16)
            | ((self.at(pos.wrapping_add(2)) as u32) << 8)
            | self.at(pos.wrapping_add(3)) as u32
    }

    fn u64(&self, pos: u64) -> u64 {
        let mut out = 0u64;
        for i in 0..8 {
            out = (out << 8) | self.at(pos.wrapping_add(i)) as u64;
        }
        out
    }

    fn kind(&self, pos: u64) -> [u8; 4] {
        [
            self.at(pos),
            self.at(pos.wrapping_add(1)),
            self.at(pos.wrapping_add(2)),
            self.at(pos.wrapping_add(3)),
        ]
    }

    fn slice(&self, from: u64, to: u64) -> Option<&'a [u8]> {
        if from < self.base || to < from {
            return None;
        }
        let start = (from - self.base) as usize;
        let end = (to - self.base) as usize;
        if end > self.bytes.len() {
            return None;
        }
        Some(&self.bytes[start..end])
    }

    fn latin1(&self, from: u64, to: u64) -> String {
        match self.slice(from, to) {
            Some(bytes) => bytes.iter().map(|b| *b as char).collect(),
            None => String::new(),
        }
    }
}

#[derive(Debug, Clone)]
struct BoxInfo {
    kind: [u8; 4],
    start: u64,
    size: u64,
    header_size: u64,
    children: Vec<BoxInfo>,
}

impl BoxInfo {
    fn end(&self) -> u64 {
        self.start + self.size
    }

    fn payload_start(&self) -> u64 {
        self.start + self.header_size
    }

    fn child(&self, kind: &[u8; 4]) -> Option<&BoxInfo> {
        self.children.iter().find(|c| &c.kind == kind)
    }
}

fn parse_boxes(v: &View, offset: u64, end: u64) -> Vec<BoxInfo> {
    let mut boxes = Vec::new();
    let mut p = offset;
    while p.saturating_add(8) <= end {
        let mut size = v.u32(p) as u64;
        let kind = v.kind(p + 4);
        let mut header_size = 8u64;
        if size == 1 {
            if p.saturating_add(16) > end {
                break;
            }
            size = v.u64(p + 8);
            header_size = 16;
        } else if size == 0 {
            size = end - p;
        }
        let Some(box_end) = p.checked_add(size) else {
            break;
        };
        if size < header_size || box_end > end {
            break;
        }
        let mut children = Vec::new();
        if is_container(&kind) {
            children = parse_boxes(v, p + header_size, box_end);
        } else if &kind == b"stsd" && p + header_size + 8 <= box_end {
            children = parse_boxes(v, p + header_size + 8, box_end);
        }
        boxes.push(BoxInfo {
            kind,
            start: p,
            size,
            header_size,
            children,
        });
        p = box_end;
    }
    boxes
}

fn find_box<'a>(root: &'a BoxInfo, kind: &[u8; 4]) -> Option<&'a BoxInfo> {
    for child in &root.children {
        if &child.kind == kind {
            return Some(child);
        }
        if let Some(hit) = find_box(child, kind) {
            return Some(hit);
        }
    }
    None
}

/* ---------------- moov / sample table ---------------- */

#[derive(Debug, Clone, Default)]
struct Track {
    handler: String,
    sample_count: usize,
    sizes: Vec<u64>,
    offsets: Vec<u64>,
    ivs: Option<Vec<SampleEnc>>,
    #[allow(dead_code)]
    kid: Option<Vec<u8>>,
    constant_iv: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Default)]
struct SampleEnc {
    iv: Vec<u8>,
    subsamples: Vec<(u32, u32)>,
}

#[derive(Debug, Clone, Default)]
struct TencInfo {
    iv_size: usize,
    kid: Option<Vec<u8>>,
    constant_iv: Option<Vec<u8>>,
}

#[derive(Debug)]
struct Analysis {
    tracks: Vec<Track>,
}

fn read_handler(v: &View, trak: &BoxInfo) -> String {
    let Some(mdia) = trak.child(b"mdia") else {
        return String::new();
    };
    let Some(hdlr) = mdia.child(b"hdlr") else {
        return String::new();
    };
    let p = hdlr.payload_start();
    v.latin1(p + 8, p + 12)
}

fn read_sample_table(v: &View, stbl: &BoxInfo) -> Result<(Vec<u64>, Vec<u64>), String> {
    let mut sizes: Vec<u64> = Vec::new();
    if let Some(stsz) = stbl.child(b"stsz") {
        let p = stsz.payload_start() + 4;
        if p + 8 > stsz.end() {
            return Err("stsz 盒越界".to_string());
        }
        let uniform = v.u32(p) as u64;
        let count = v.u32(p + 4) as usize;
        if count > MAX_SAMPLES {
            return Err("样本数量异常".to_string());
        }
        if uniform > 0 {
            sizes.resize(count, uniform);
        } else {
            let end = p + 8 + count as u64 * 4;
            if end > stsz.end() {
                return Err("stsz 表越界".to_string());
            }
            sizes.reserve(count);
            for i in 0..count {
                sizes.push(v.u32(p + 8 + i as u64 * 4) as u64);
            }
        }
    }

    let mut stsc_entries: Vec<(u64, u64)> = Vec::new();
    if let Some(stsc) = stbl.child(b"stsc") {
        let p = stsc.payload_start() + 4;
        if p + 4 > stsc.end() {
            return Err("stsc 盒越界".to_string());
        }
        let n = v.u32(p) as usize;
        if n > MAX_SAMPLES || p + 4 + n as u64 * 12 > stsc.end() {
            return Err("stsc 表越界".to_string());
        }
        for i in 0..n {
            let q = p + 4 + i as u64 * 12;
            stsc_entries.push((v.u32(q) as u64, v.u32(q + 4) as u64));
        }
    }

    let mut chunk_offsets: Vec<u64> = Vec::new();
    if let Some(stco) = stbl.child(b"stco") {
        let p = stco.payload_start() + 4;
        if p + 4 > stco.end() {
            return Err("stco 盒越界".to_string());
        }
        let n = v.u32(p) as usize;
        if n > MAX_SAMPLES || p + 4 + n as u64 * 4 > stco.end() {
            return Err("stco 表越界".to_string());
        }
        for i in 0..n {
            chunk_offsets.push(v.u32(p + 4 + i as u64 * 4) as u64);
        }
    } else if let Some(co64) = stbl.child(b"co64") {
        let p = co64.payload_start() + 4;
        if p + 4 > co64.end() {
            return Err("co64 盒越界".to_string());
        }
        let n = v.u32(p) as usize;
        if n > MAX_SAMPLES || p + 4 + n as u64 * 8 > co64.end() {
            return Err("co64 表越界".to_string());
        }
        for i in 0..n {
            chunk_offsets.push(v.u64(p + 4 + i as u64 * 8));
        }
    }

    let mut offsets: Vec<u64> = Vec::new();
    for (e, &(first_chunk, samples_per_chunk)) in stsc_entries.iter().enumerate() {
        let last_chunk = if e + 1 < stsc_entries.len() {
            stsc_entries[e + 1].0.saturating_sub(1)
        } else {
            chunk_offsets.len() as u64
        };
        if first_chunk == 0 || last_chunk >= chunk_offsets.len() as u64 + 1 {
            continue;
        }
        let mut ch = first_chunk;
        while ch <= last_chunk {
            let idx = (ch - 1) as usize;
            if idx >= chunk_offsets.len() {
                break;
            }
            let mut off = chunk_offsets[idx];
            for _ in 0..samples_per_chunk {
                let sample_idx = offsets.len();
                if sample_idx >= sizes.len() {
                    break;
                }
                offsets.push(off);
                off = off.saturating_add(sizes[sample_idx]);
            }
            ch += 1;
        }
    }
    Ok((sizes, offsets))
}

fn entry_fixed_header(kind: &[u8; 4]) -> Option<u64> {
    const VISUAL: [&[u8; 4]; 13] = [
        b"encv", b"hvc1", b"hev1", b"avc1", b"av01", b"mp4v", b"vp08", b"vp09", b"dvav", b"dva1",
        b"vvc1", b"vvi1", b"bvc2",
    ];
    const AUDIO: [&[u8; 4]; 8] = [
        b"enca", b"mp4a", b"ac-3", b"ec-3", b"Opus", b"fLaC", b"samr", b"sawb",
    ];
    if VISUAL.iter().any(|k| *k == kind) || kind == b"bv2C" {
        return Some(78);
    }
    if AUDIO.iter().any(|k| *k == kind) {
        return Some(28);
    }
    None
}

fn parse_tenc_box(v: &View, tenc: &BoxInfo) -> Result<TencInfo, String> {
    let p = tenc.payload_start();
    if p + 10 > tenc.end() {
        return Err("tenc 盒越界".to_string());
    }
    let version = v.at(p);
    let flags = v.u24(p + 1);
    let (iv_size, q) = if version == 0 {
        (v.at(p + 4) as usize, p + 5)
    } else {
        (v.at(p + 9) as usize, p + 10)
    };
    if q + 16 > tenc.end() {
        return Err("tenc KID 越界".to_string());
    }
    let kid = v.slice(q, q + 16).map(|s| s.to_vec());
    let mut constant_iv = None;
    if (flags & 0x01) != 0 && iv_size > 0 {
        if q + 16 + iv_size as u64 > tenc.end() {
            return Err("tenc constant IV 越界".to_string());
        }
        constant_iv = v.slice(q + 16, q + 16 + iv_size as u64).map(|s| s.to_vec());
    }
    Ok(TencInfo {
        iv_size,
        kid,
        constant_iv,
    })
}

fn read_tenc(v: &View, trak: &BoxInfo) -> Result<Option<TencInfo>, String> {
    let Some(stsd) = find_box(trak, b"stsd") else {
        return Ok(None);
    };
    for entry in &stsd.children {
        let Some(fixed) = entry_fixed_header(&entry.kind) else {
            continue;
        };
        let kids_start = entry.start + 8 + fixed;
        if kids_start > entry.end() {
            continue;
        }
        let entry_kids = parse_boxes(v, kids_start, entry.end());
        for c in &entry_kids {
            if &c.kind != b"sinf" {
                continue;
            }
            let inner = parse_boxes(v, c.start + c.header_size, c.end());
            let mut tenc_box: Option<BoxInfo> = None;
            for b in &inner {
                if &b.kind == b"schm" {
                    let p = b.payload_start() + 4;
                    if p + 4 <= b.end() {
                        let scheme = v.latin1(p, p + 4);
                        if scheme != "cenc" {
                            return Err(format!("不支持的媒体加密方案: {scheme}"));
                        }
                    }
                } else if &b.kind == b"tenc" {
                    tenc_box = Some(b.clone());
                } else if &b.kind == b"schi" {
                    let schi_kids = parse_boxes(v, b.start + b.header_size, b.end());
                    for sk in &schi_kids {
                        if &sk.kind == b"tenc" {
                            tenc_box = Some(sk.clone());
                        }
                    }
                }
            }
            if let Some(t) = tenc_box {
                return Ok(Some(parse_tenc_box(v, &t)?));
            }
        }
    }
    Ok(None)
}

fn estimate_senc_span(v: &View, start: u64, end: u64, count: usize) -> u64 {
    let mut q = start;
    let mut n = 0usize;
    while q + 18 <= end && n < count {
        let subsample_count = v.u16(q + 16) as u64;
        q += 16 + 2 + subsample_count * 6;
        n += 1;
    }
    if q > end { end - start } else { q - start }
}

fn read_senc(
    v: &View,
    senc: &BoxInfo,
    count: usize,
    tenc_iv_size: usize,
) -> Result<Vec<SampleEnc>, String> {
    let p = senc.payload_start();
    if p + 8 > senc.end() {
        return Err("senc 盒越界".to_string());
    }
    let flags = v.u24(p + 1);
    let box_count = v.u32(p + 4) as usize;
    if box_count > MAX_SAMPLES {
        return Err("senc 样本数量异常".to_string());
    }
    let has_subsample = (flags & 0x02) != 0;
    let mut payload = senc.end() - (p + 8);
    if has_subsample {
        payload = estimate_senc_span(v, p + 8, senc.end(), box_count);
    }
    let mut iv_size = if box_count > 0 {
        (payload / box_count as u64) as usize
    } else {
        16
    };
    if iv_size != 8 && iv_size != 16 {
        iv_size = if tenc_iv_size == 8 { 8 } else { 16 };
    }
    if tenc_iv_size == 8 || tenc_iv_size == 16 {
        iv_size = tenc_iv_size;
    }
    let mut out = Vec::with_capacity(box_count.max(count));
    let mut q = p + 8;
    for _ in 0..box_count {
        if q + iv_size as u64 > senc.end() {
            break;
        }
        let iv = v
            .slice(q, q + iv_size as u64)
            .map(|s| s.to_vec())
            .unwrap_or_default();
        q += iv_size as u64;
        let mut subsamples = Vec::new();
        if has_subsample {
            if q + 2 > senc.end() {
                break;
            }
            let n = v.u16(q) as usize;
            q += 2;
            if q + n as u64 * 6 > senc.end() {
                break;
            }
            subsamples.reserve(n);
            for _ in 0..n {
                let clear = v.u16(q) as u32;
                let protected = v.u32(q + 2);
                subsamples.push((clear, protected));
                q += 6;
            }
        }
        out.push(SampleEnc { iv, subsamples });
    }
    Ok(out)
}

fn analyze_encrypted_tracks(v: &View) -> Result<Analysis, String> {
    let top = parse_boxes(v, v.base, v.base + v.bytes.len() as u64);
    let moov = top
        .iter()
        .find(|b| &b.kind == b"moov")
        .ok_or_else(|| "不是有效的 MP4：缺少 moov 盒".to_string())?;
    let mut out = Analysis { tracks: Vec::new() };
    for trak in &moov.children {
        if &trak.kind != b"trak" {
            continue;
        }
        let Some(mdia) = trak.child(b"mdia") else {
            continue;
        };
        let Some(minf) = mdia.child(b"minf") else {
            continue;
        };
        let Some(stbl) = minf.child(b"stbl") else {
            continue;
        };
        let handler = read_handler(v, trak);
        let (sizes, offsets) = read_sample_table(v, stbl)?;
        let sample_count = sizes.len();
        if sample_count == 0 {
            continue;
        }
        let mut senc_box: Option<BoxInfo> = stbl.child(b"senc").cloned();
        if senc_box.is_none() {
            senc_box = find_box(trak, b"senc").cloned();
        }
        let tenc = read_tenc(v, trak)?;
        let tenc_iv_size = tenc.as_ref().map(|t| t.iv_size).unwrap_or(0);
        let ivs = match &senc_box {
            Some(s) => Some(read_senc(v, s, sample_count, tenc_iv_size)?),
            None => None,
        };
        out.tracks.push(Track {
            handler,
            sample_count,
            sizes,
            offsets,
            ivs,
            kid: tenc.as_ref().and_then(|t| t.kid.clone()),
            constant_iv: tenc.as_ref().and_then(|t| t.constant_iv.clone()),
        });
    }
    if out.tracks.is_empty() {
        return Err("未找到可处理的媒体轨道".to_string());
    }
    Ok(out)
}

/// Locate the (single) `moov` span by walking top-level box headers.
fn find_moov(file: &mut File, file_len: u64) -> Result<(u64, u64), String> {
    let mut p = 0u64;
    let mut found: Option<(u64, u64)> = None;
    let mut head = [0u8; 16];
    while p + 8 <= file_len {
        file.seek(SeekFrom::Start(p))
            .map_err(|e| format!("读取媒体文件失败: {e}"))?;
        file.read_exact(&mut head[..8])
            .map_err(|e| format!("读取媒体文件失败: {e}"))?;
        let mut size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as u64;
        let kind = [head[4], head[5], head[6], head[7]];
        let mut header_size = 8u64;
        if size == 1 {
            if p + 16 > file_len {
                return Err("媒体盒头越界".to_string());
            }
            file.read_exact(&mut head[8..16])
                .map_err(|e| format!("读取媒体文件失败: {e}"))?;
            size = u64::from_be_bytes([
                head[8], head[9], head[10], head[11], head[12], head[13], head[14], head[15],
            ]);
            header_size = 16;
        } else if size == 0 {
            size = file_len - p;
        }
        if size < header_size || p.saturating_add(size) > file_len {
            return Err("媒体盒结构损坏".to_string());
        }
        if &kind == b"moov" {
            if found.is_some() {
                return Err("媒体包含多个 moov 盒".to_string());
            }
            found = Some((p, size));
        }
        p += size;
    }
    found.ok_or_else(|| "媒体缺少 moov 盒".to_string())
}

fn avcc_self_ok(plain: &[u8]) -> bool {
    let n = plain.len();
    if n < 5 {
        return false;
    }
    if plain[0] == 0 && plain[1] == 0 && (plain[2] == 1 || (plain[2] == 0 && plain[3] == 1)) {
        return true;
    }
    let mut off = 0usize;
    let mut nals = 0usize;
    while off + 5 <= n {
        let len = u32::from_be_bytes([plain[off], plain[off + 1], plain[off + 2], plain[off + 3]])
            as usize;
        if len == 0 || off + 4 + len > n {
            return false;
        }
        if (plain[off + 4] & 0x80) != 0 {
            return false;
        }
        off += 4 + len;
        nals += 1;
        if nals > 64 {
            return false;
        }
    }
    nals > 0 && (off == n || n - off <= 3)
}

fn pick_probe_indices(track: &Track) -> Vec<usize> {
    let n = track.sample_count;
    if n == 0 {
        return Vec::new();
    }
    let mut cand = vec![0usize, 1, 2, n / 4, n / 2, n.saturating_sub(1)];
    cand.sort_unstable();
    cand.dedup();
    cand.into_iter()
        .filter(|&i| track.sizes.get(i).copied().unwrap_or(0) >= 8)
        .collect()
}

fn read_sample(file: &mut File, offset: u64, size: usize) -> Result<Vec<u8>, String> {
    if size > MAX_MOOV_BYTES as usize {
        return Err("媒体样本过大".to_string());
    }
    let mut buf = vec![0u8; size];
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| format!("读取媒体样本失败: {e}"))?;
    file.read_exact(&mut buf)
        .map_err(|e| format!("读取媒体样本失败: {e}"))?;
    Ok(buf)
}

fn verify_video_iv(
    file: &mut File,
    store_len: u64,
    track: &Track,
    key: &[u8; 16],
    candidates: &[Vec<u8>],
) -> Option<Vec<u8>> {
    let has_ivs = track
        .ivs
        .as_ref()
        .map(|ivs| ivs.len() >= track.sample_count)
        .unwrap_or(false);
    let list: Vec<Vec<u8>> = if has_ivs {
        track
            .ivs
            .as_ref()
            .and_then(|ivs| ivs.first())
            .map(|s| vec![s.iv.clone()])
            .unwrap_or_default()
    } else {
        candidates.to_vec()
    };
    let probes = pick_probe_indices(track);
    if probes.is_empty() {
        return None;
    }
    for cand in &list {
        let mut tested = 0usize;
        let mut ok = 0usize;
        for &i in &probes {
            let Some(&off) = track.offsets.get(i) else {
                continue;
            };
            let size = track.sizes.get(i).copied().unwrap_or(0);
            if size == 0 || off + size > store_len {
                continue;
            }
            let Some(counter) = counter_for(track, Some(cand), i) else {
                continue;
            };
            let Ok(mut sample) = read_sample(file, off, size as usize) else {
                continue;
            };
            let enc = track.ivs.as_ref().and_then(|ivs| ivs.get(i));
            decrypt_sample_bytes(key, counter, &mut sample, enc);
            tested += 1;
            if avcc_self_ok(&sample) {
                ok += 1;
            }
        }
        if tested > 0 && ok == tested {
            return Some(cand.clone());
        }
    }
    None
}

fn decrypt_in_place(file: &mut File, file_len: u64, key: &[u8; 16]) -> Result<(), String> {
    let (moov_start, moov_size) = find_moov(file, file_len)?;
    if moov_size < 8 || moov_size > MAX_MOOV_BYTES {
        return Err("媒体索引无效或过大".to_string());
    }
    let mut moov_bytes = vec![0u8; moov_size as usize];
    file.seek(SeekFrom::Start(moov_start))
        .map_err(|e| format!("读取媒体索引失败: {e}"))?;
    file.read_exact(&mut moov_bytes)
        .map_err(|e| format!("读取媒体索引失败: {e}"))?;
    let analysis = analyze_encrypted_tracks(&View::new(&moov_bytes, moov_start))?;

    let mut video_index = None;
    for (idx, track) in analysis.tracks.iter().enumerate() {
        if track.handler == "vide" {
            video_index = Some(idx);
            break;
        }
    }
    let video_idx = video_index.unwrap_or(0);
    let video = &analysis.tracks[video_idx];
    if video.sample_count != video.offsets.len() || video.sample_count != video.sizes.len() {
        return Err("媒体样本索引不完整".to_string());
    }
    let candidates = base_iv_hex_candidates(video);
    if video.ivs.is_none() && candidates.is_empty() {
        return Err("媒体缺少解密 IV".to_string());
    }
    let video_iv = verify_video_iv(file, file_len, video, key, &candidates)
        .ok_or_else(|| "媒体解密校验失败，请重新选择清晰度".to_string())?;

    let mut total = 0usize;
    for track in &analysis.tracks {
        if track.sample_count != track.offsets.len() || track.sample_count != track.sizes.len() {
            return Err("媒体样本索引不完整".to_string());
        }
        for i in 0..track.sample_count {
            let off = track.offsets[i];
            let size = track.sizes[i];
            if off.checked_add(size).map_or(true, |end| end > file_len) {
                return Err("媒体样本越界".to_string());
            }
            if size > 0 {
                total += 1;
            }
        }
    }

    let mut decrypted = 0usize;
    for (idx, track) in analysis.tracks.iter().enumerate() {
        let candidates = base_iv_hex_candidates(track);
        let base_iv: Vec<u8> = if candidates.is_empty() {
            video_iv.clone()
        } else {
            candidates[0].clone()
        };
        ensure_track_iv_source(track, &base_iv, idx == video_idx)?;
        for i in 0..track.sample_count {
            let off = track.offsets[i];
            let size = track.sizes[i];
            if size == 0 {
                continue;
            }
            let Some(counter) = counter_for(track, Some(&base_iv), i) else {
                return Err("媒体样本缺少 IV".to_string());
            };
            let mut sample = read_sample(file, off, size as usize)?;
            let enc = track.ivs.as_ref().and_then(|ivs| ivs.get(i));
            decrypt_sample_bytes(key, counter, &mut sample, enc);
            file.seek(SeekFrom::Start(off))
                .map_err(|e| format!("写入媒体样本失败: {e}"))?;
            file.write_all(&sample)
                .map_err(|e| format!("写入媒体样本失败: {e}"))?;
            decrypted += 1;
        }
    }
    if decrypted != total {
        return Err("媒体处理不完整".to_string());
    }
    Ok(())
}

fn ensure_track_iv_source(track: &Track, base_iv: &[u8], is_video: bool) -> Result<(), String> {
    let has_ivs = track.ivs.as_ref().map(|v| !v.is_empty()).unwrap_or(false);
    if has_ivs || !base_iv.is_empty() {
        let _ = is_video;
        return Ok(());
    }
    Err("媒体轨道缺少 IV".to_string())
}

/* ---------------- CENC signalling strip ---------------- */

fn u32_at(buf: &[u8], pos: usize) -> u32 {
    u32::from_be_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]])
}

fn u64_at(buf: &[u8], pos: usize) -> u64 {
    let mut out = 0u64;
    for i in 0..8 {
        out = (out << 8) | buf[pos + i] as u64;
    }
    out
}

fn put_u32(buf: &mut [u8], pos: usize, value: u64) -> Result<(), String> {
    if value > u32::MAX as u64 {
        return Err("盒尺寸越界，放弃剥离".to_string());
    }
    let bytes = (value as u32).to_be_bytes();
    if pos + 4 > buf.len() {
        return Err("盒尺寸写入越界".to_string());
    }
    buf[pos..pos + 4].copy_from_slice(&bytes);
    Ok(())
}

fn put_u64(buf: &mut [u8], pos: usize, value: u64) -> Result<(), String> {
    if pos + 8 > buf.len() {
        return Err("盒尺寸写入越界".to_string());
    }
    buf[pos..pos + 8].copy_from_slice(&value.to_be_bytes());
    Ok(())
}

fn patch_box_size(head: &mut [u8], b: &BoxInfo, new_size: u64) -> Result<(), String> {
    if b.header_size != 8 {
        return Err("64 位盒尺寸，放弃剥离".to_string());
    }
    if new_size < 8 || new_size > u32::MAX as u64 {
        return Err("盒尺寸越界，放弃剥离".to_string());
    }
    put_u32(head, b.start as usize, new_size)
}

fn is_plain_entry_type(kind: &[u8; 4]) -> bool {
    if kind == b"encv" || kind == b"enca" {
        return false;
    }
    entry_fixed_header(kind).is_some()
}

fn plain_entry_type(head: &[u8], entry: &BoxInfo, sinf: &BoxInfo) -> Option<[u8; 4]> {
    let head_view = View::whole(head);
    let inner = parse_boxes(&head_view, sinf.start + sinf.header_size, sinf.end());
    for b in &inner {
        if &b.kind == b"frma" && b.size >= 12 && b.header_size == 8 {
            let pos = (b.start + 8) as usize;
            if pos + 4 <= head.len() {
                let f = [head[pos], head[pos + 1], head[pos + 2], head[pos + 3]];
                if is_plain_entry_type(&f) {
                    return Some(f);
                }
            }
        }
    }
    let fixed = entry_fixed_header(&entry.kind)?;
    let kids = parse_boxes(&head_view, entry.start + 8 + fixed, entry.end());
    for b in &kids {
        match &b.kind {
            b"hvcC" => return Some(*b"hvc1"),
            b"avcC" => return Some(*b"avc1"),
            b"av1C" => return Some(*b"av01"),
            b"esds" => return Some(*b"mp4a"),
            b"vvcC" => return Some(*b"vvc1"),
            _ => {}
        }
    }
    None
}

fn rewrite_entry_type(head: &mut [u8], entry: &BoxInfo, sinf: &BoxInfo) -> Result<(), String> {
    let plain = plain_entry_type(head, entry, sinf)
        .ok_or_else(|| "无法确定样本条目原始类型，放弃剥离".to_string())?;
    let pos = (entry.start + 4) as usize;
    if pos + 4 > head.len() {
        return Err("样本条目越界".to_string());
    }
    head[pos..pos + 4].copy_from_slice(&plain);
    Ok(())
}

fn prune_encryption(
    head: &mut [u8],
    b: &BoxInfo,
    removals: &mut Vec<(u64, u64)>,
) -> Result<u64, String> {
    if &b.kind == b"stsd" {
        let mut removed_total = 0u64;
        for entry in &b.children {
            let fixed = entry_fixed_header(&entry.kind)
                .ok_or_else(|| "未知样本条目类型".to_string())?;
            let view = View::whole(head);
            let kids = parse_boxes(&view, entry.start + 8 + fixed, entry.end());
            let mut removed_entry = 0u64;
            for c in &kids {
                if &c.kind == b"sinf" {
                    removals.push((c.start, c.end()));
                    removed_entry += c.size;
                    rewrite_entry_type(head, entry, c)?;
                } else {
                    removed_entry += prune_encryption(head, c, removals)?;
                }
            }
            if removed_entry > 0 {
                patch_box_size(head, entry, entry.size - removed_entry)?;
                removed_total += removed_entry;
            }
        }
        if removed_total > 0 {
            patch_box_size(head, b, b.size - removed_total)?;
        }
        return Ok(removed_total);
    }

    let mut removed = 0u64;
    let skip_kind: Option<&[u8; 4]> = if &b.kind == b"stbl" {
        Some(b"senc")
    } else if &b.kind == b"moov" {
        Some(b"pssh")
    } else {
        None
    };
    if let Some(kind) = skip_kind {
        for c in &b.children {
            let remove = if &b.kind == b"stbl" {
                matches!(&c.kind, b"senc" | b"saio" | b"saiz")
            } else {
                &c.kind == b"pssh"
            };
            if remove {
                removals.push((c.start, c.end()));
                removed += c.size;
            } else {
                let _ = kind;
            }
        }
    }
    for c in &b.children {
        if let Some(_) = skip_kind {
            let remove = if &b.kind == b"stbl" {
                matches!(&c.kind, b"senc" | b"saio" | b"saiz")
            } else {
                &c.kind == b"pssh"
            };
            if remove {
                continue;
            }
        }
        removed += prune_encryption(head, c, removals)?;
    }
    if removed > 0 {
        patch_box_size(head, b, b.size - removed)?;
    }
    Ok(removed)
}

fn patch_chunk_offsets(
    head: &mut [u8],
    stbl: &BoxInfo,
    kind: &[u8; 4],
    width: usize,
    delta: u64,
    moov_end: u64,
) -> Result<(), String> {
    let Some(b) = stbl.child(kind) else {
        return Ok(());
    };
    if b.header_size != 8 {
        return Err("64 位偏移盒，放弃剥离".to_string());
    }
    let mut p = b.start + 12;
    if p + 4 > b.end() || p + 4 > head.len() as u64 {
        return Err("偏移表越界".to_string());
    }
    let n = u32_at(head, p as usize) as u64;
    p += 4;
    if p + n * width as u64 > b.end() || p + n * width as u64 > head.len() as u64 {
        return Err("偏移表长度异常，放弃剥离".to_string());
    }
    for _ in 0..n {
        let pos = p as usize;
        let v = if width == 4 {
            u32_at(head, pos) as u64
        } else {
            u64_at(head, pos)
        };
        if v < moov_end {
            return Err("chunk 偏移落在 moov 之前，放弃剥离".to_string());
        }
        if width == 4 {
            put_u32(head, pos, v - delta)?;
        } else {
            put_u64(head, pos, v - delta)?;
        }
        p += width as u64;
    }
    Ok(())
}

fn strip_encryption(in_path: &Path, out_path: &Path) -> Result<(), String> {
    let file_len = fs::metadata(in_path)
        .map_err(|e| format!("读取媒体文件失败: {e}"))?
        .len();
    if file_len < 16 || file_len > MAX_MEDIA_BYTES {
        return Err("媒体文件大小异常".to_string());
    }
    let mut file = File::open(in_path).map_err(|e| format!("打开媒体文件失败: {e}"))?;
    let mut hdr = [0u8; 16];
    let mut moov_start: Option<u64> = None;
    let mut moov_end: u64 = 0;
    let mut mdat_start: Option<u64> = None;
    let mut mdat_header_size: u64 = 8;
    let mut ftyp_first = false;
    let mut p = 0u64;
    while p + 8 <= file_len {
        file.seek(SeekFrom::Start(p))
            .map_err(|e| format!("读取媒体文件失败: {e}"))?;
        file.read_exact(&mut hdr[..8])
            .map_err(|e| format!("读取媒体文件失败: {e}"))?;
        let mut size = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as u64;
        let kind = [hdr[4], hdr[5], hdr[6], hdr[7]];
        let mut hs = 8u64;
        if size == 1 {
            file.read_exact(&mut hdr[8..16])
                .map_err(|e| format!("读取媒体文件失败: {e}"))?;
            size = u64::from_be_bytes([
                hdr[8], hdr[9], hdr[10], hdr[11], hdr[12], hdr[13], hdr[14], hdr[15],
            ]);
            hs = 16;
        } else if size == 0 {
            size = file_len - p;
        }
        if size < hs || p.saturating_add(size) > file_len {
            return Err("媒体封装结构异常".to_string());
        }
        if p == 0 {
            if &kind != b"ftyp" {
                return Err("媒体封装缺少 ftyp".to_string());
            }
            ftyp_first = true;
        }
        if &kind == b"moov" {
            if moov_start.is_some() {
                return Err("媒体包含多个 moov".to_string());
            }
            moov_start = Some(p);
            moov_end = p + size;
        } else if &kind == b"mdat" {
            mdat_start = Some(p);
            mdat_header_size = hs;
            break;
        }
        p += size;
    }
    let (Some(_moov_start), Some(mdat_start)) = (moov_start, mdat_start) else {
        return Err("媒体封装缺少 moov 或 mdat".to_string());
    };
    if !ftyp_first || mdat_start < moov_end {
        return Err("暂不支持尾部 moov 的媒体封装".to_string());
    }

    // Only free/skip boxes are allowed between moov and mdat.
    let mut q = moov_end;
    while q < mdat_start {
        file.seek(SeekFrom::Start(q))
            .map_err(|e| format!("读取媒体文件失败: {e}"))?;
        file.read_exact(&mut hdr[..8])
            .map_err(|e| format!("读取媒体文件失败: {e}"))?;
        let mut size = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as u64;
        let kind = [hdr[4], hdr[5], hdr[6], hdr[7]];
        let mut hs = 8u64;
        if size == 1 {
            file.read_exact(&mut hdr[8..16])
                .map_err(|e| format!("读取媒体文件失败: {e}"))?;
            size = u64::from_be_bytes([
                hdr[8], hdr[9], hdr[10], hdr[11], hdr[12], hdr[13], hdr[14], hdr[15],
            ]);
            hs = 16;
        } else if size == 0 {
            return Err("中段盒不允许延伸到文件尾".to_string());
        }
        if size < hs || q + size > mdat_start {
            return Err("媒体封装中段盒异常".to_string());
        }
        if &kind != b"free" && &kind != b"skip" {
            return Err("moov 与 mdat 之间存在未知盒".to_string());
        }
        q += size;
    }

    let head_len = mdat_start + mdat_header_size;
    if head_len > MAX_HEAD_BYTES {
        return Err("媒体头部过大".to_string());
    }
    let mut head = vec![0u8; head_len as usize];
    file.seek(SeekFrom::Start(0))
        .map_err(|e| format!("读取媒体文件失败: {e}"))?;
    file.read_exact(&mut head)
        .map_err(|e| format!("读取媒体文件失败: {e}"))?;

    let parse_end = mdat_start;
    let head_view = View::whole(&head);
    let top = parse_boxes(&head_view, 0, parse_end);
    let Some(moov) = top.iter().find(|b| &b.kind == b"moov") else {
        return Err("媒体缺少 moov".to_string());
    };
    if top.last().map(|b| b.end()) != Some(parse_end) {
        return Err("媒体盒链不完整".to_string());
    }

    let mut removals: Vec<(u64, u64)> = Vec::new();
    let delta = prune_encryption(&mut head, moov, &mut removals)?;
    if delta == 0 {
        return Err("没有可剥离的加密信令".to_string());
    }

    for trak in &moov.children {
        if &trak.kind != b"trak" {
            continue;
        }
        let Some(mdia) = trak.child(b"mdia") else {
            continue;
        };
        let Some(minf) = mdia.child(b"minf") else {
            continue;
        };
        let Some(stbl) = minf.child(b"stbl") else {
            continue;
        };
        patch_chunk_offsets(&mut head, stbl, b"stco", 4, delta, moov_end)?;
        patch_chunk_offsets(&mut head, stbl, b"co64", 8, delta, moov_end)?;
    }

    removals.sort_by_key(|r| r.0);
    for i in 1..removals.len() {
        if removals[i].0 < removals[i - 1].1 {
            return Err("媒体加密盒区间重叠".to_string());
        }
    }
    let mdat_payload = mdat_start + mdat_header_size;
    let _ = fs::remove_file(out_path);
    {
        let mut out = File::create(out_path).map_err(|e| format!("写入媒体文件失败: {e}"))?;
        let mut copied = 0u64;
        for &(start, end) in &removals {
            if start < copied || end > head_len {
                return Err("媒体加密盒区间异常".to_string());
            }
            out.write_all(&head[copied as usize..start as usize])
                .map_err(|e| format!("写入媒体文件失败: {e}"))?;
            copied = end;
        }
        out.write_all(&head[copied as usize..])
            .map_err(|e| format!("写入媒体文件失败: {e}"))?;
        file.seek(SeekFrom::Start(mdat_payload))
            .map_err(|e| format!("读取媒体文件失败: {e}"))?;
        let mut limited = file.take(file_len - mdat_payload);
        let copied_payload = std::io::copy(&mut limited, &mut out)
            .map_err(|e| format!("写入媒体文件失败: {e}"))?;
        if copied_payload != file_len - mdat_payload {
            return Err("媒体文件不完整".to_string());
        }
        out.flush().map_err(|e| format!("写入媒体文件失败: {e}"))?;
    }

    // Self-verify the produced file before letting the caller publish it.
    let verify = (|| -> Result<(), String> {
        let out_len = fs::metadata(out_path)
            .map_err(|e| format!("校验媒体文件失败: {e}"))?
            .len();
        if out_len != file_len - delta {
            return Err("媒体文件尺寸校验失败".to_string());
        }
        let out_mdat_start = mdat_start - delta;
        let verify_len = (out_mdat_start + mdat_header_size) as usize;
        let mut vhead = vec![0u8; verify_len];
        File::open(out_path)
            .and_then(|mut f| f.read_exact(&mut vhead))
            .map_err(|e| format!("校验媒体文件失败: {e}"))?;
        let vview = View::whole(&vhead);
        let chk = parse_boxes(&vview, 0, out_mdat_start);
        if chk.is_empty() || &chk[0].kind != b"ftyp" {
            return Err("媒体文件盒链校验失败".to_string());
        }
        if chk.last().map(|b| b.end()) != Some(out_mdat_start) {
            return Err("媒体文件盒链校验失败".to_string());
        }
        let mdat_pos = out_mdat_start as usize;
        let size_field = u32_at(&vhead, mdat_pos) as u64;
        let mdat_size = if size_field == 1 {
            u64_at(&vhead, mdat_pos + 8)
        } else {
            size_field
        };
        if mdat_size != out_len - out_mdat_start {
            return Err("媒体 mdat 尺寸校验失败".to_string());
        }
        let Some(moov2) = chk.iter().find(|b| &b.kind == b"moov") else {
            return Err("媒体文件缺少 moov".to_string());
        };
        for trak in &moov2.children {
            if &trak.kind != b"trak" {
                continue;
            }
            let mdia = trak.child(b"mdia");
            let stbl = mdia
                .and_then(|m| m.child(b"minf"))
                .and_then(|m| m.child(b"stbl"));
            let Some(stbl) = stbl else {
                continue;
            };
            if stbl.child(b"senc").is_some()
                || stbl.child(b"saio").is_some()
                || stbl.child(b"saiz").is_some()
            {
                return Err("媒体加密信令未清除".to_string());
            }
            if let Some(stsd) = stbl.child(b"stsd") {
                for entry in &stsd.children {
                    if !is_plain_entry_type(&entry.kind) {
                        return Err("样本条目类型未还原".to_string());
                    }
                    let fixed = entry_fixed_header(&entry.kind)
                        .ok_or_else(|| "样本条目类型异常".to_string())?;
                    let kids = parse_boxes(&vview, entry.start + 8 + fixed, entry.end());
                    if kids.iter().any(|c| &c.kind == b"sinf") {
                        return Err("样本条目 sinf 未清除".to_string());
                    }
                }
            }
        }
        Ok(())
    })();
    if let Err(err) = verify {
        let _ = fs::remove_file(out_path);
        return Err(err);
    }
    Ok(())
}

/* ---------------- public file/cache helpers ---------------- */

fn copy_file(source: &Path, target: &Path) -> Result<(), String> {
    let mut input = File::open(source).map_err(|e| format!("打开媒体文件失败: {e}"))?;
    let mut output = File::create(target).map_err(|e| format!("创建媒体临时文件失败: {e}"))?;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = input
            .read(&mut buf)
            .map_err(|e| format!("读取媒体文件失败: {e}"))?;
        if n == 0 {
            break;
        }
        output
            .write_all(&buf[..n])
            .map_err(|e| format!("写入媒体文件失败: {e}"))?;
    }
    output.flush().map_err(|e| format!("写入媒体文件失败: {e}"))?;
    Ok(())
}

/// Decrypt a CENC MP4 file into a plain playable MP4 at `out`.
pub fn decrypt_file(source: &Path, out: &Path, key: &[u8; 16]) -> Result<(), String> {
    let meta = fs::metadata(source).map_err(|e| format!("读取媒体文件失败: {e}"))?;
    if !meta.is_file() || meta.len() == 0 {
        return Err("媒体文件不存在或为空".to_string());
    }
    if meta.len() > MAX_MEDIA_BYTES {
        return Err("媒体文件过大，无法解密".to_string());
    }
    if let Ok(out_meta) = fs::metadata(out) {
        if out_meta.is_file() && source.canonicalize().ok() == out.canonicalize().ok() {
            return Err("密文和输出不能是同一个文件".to_string());
        }
    }
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建媒体输出目录失败: {e}"))?;
    }
    let token = unique_suffix();
    let raw_path = PathBuf::from(format!("{}.raw-{token}.tmp", out.display()));
    let play_path = PathBuf::from(format!("{}.play-{token}.tmp", out.display()));
    let cleanup = |paths: &[&Path]| {
        for p in paths {
            let _ = fs::remove_file(p);
        }
    };
    let result = (|| -> Result<(), String> {
        copy_file(source, &raw_path)?;
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&raw_path)
            .map_err(|e| format!("打开媒体临时文件失败: {e}"))?;
        let raw_len = file
            .metadata()
            .map_err(|e| format!("读取媒体临时文件失败: {e}"))?
            .len();
        decrypt_in_place(&mut file, raw_len, key)?;
        drop(file);
        strip_encryption(&raw_path, &play_path)?;
        let _ = fs::remove_file(out);
        fs::rename(&play_path, out).map_err(|e| format!("发布解密媒体失败: {e}"))?;
        Ok(())
    })();
    if result.is_err() {
        cleanup(&[&raw_path, &play_path]);
    } else {
        cleanup(&[&raw_path]);
    }
    result
}

/// Deterministic cache path for a decrypted media identity (URL + key etc.).
pub fn cache_file_path(cache_dir: &Path, identity: &str) -> PathBuf {
    let digest = Sha256::digest(identity.as_bytes());
    cache_dir.join(format!("{}.mp4", hex::encode(&digest[..16])))
}

/// Best-effort cache pruning: keeps the total directory under `CACHE_BUDGET_BYTES`
/// by deleting the least recently modified files, never touching `keep`.
pub fn prune_cache(cache_dir: &Path, keep: &Path) {
    let Ok(read_dir) = fs::read_dir(cache_dir) else {
        return;
    };
    let mut entries: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let mut total = 0u64;
    for entry in read_dir.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let modified = meta.modified().unwrap_or(UNIX_EPOCH);
        total = total.saturating_add(meta.len());
        entries.push((modified, meta.len(), path));
    }
    if total <= CACHE_BUDGET_BYTES {
        return;
    }
    entries.sort_by_key(|(modified, _, _)| *modified);
    for (_, len, path) in entries {
        if total <= CACHE_BUDGET_BYTES {
            break;
        }
        if path == keep {
            continue;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

/// Decrypt an already downloaded encrypted file into the shared cache (or return an existing hit).
pub fn decrypt_to_cache(
    cache_dir: &Path,
    identity: &str,
    encrypted_path: &Path,
    key: &[u8; 16],
) -> Result<PathBuf, String> {
    let final_path = cache_file_path(cache_dir, identity);
    if fs::metadata(&final_path).map(|m| m.len() > 0).unwrap_or(false) {
        return Ok(final_path);
    }
    fs::create_dir_all(cache_dir).map_err(|e| format!("创建媒体缓存目录失败: {e}"))?;
    let temp_path = cache_dir.join(format!("dec-{}.tmp", unique_suffix()));
    let result = decrypt_file(encrypted_path, &temp_path, key);
    if let Err(err) = result {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    let _ = fs::remove_file(&final_path);
    fs::rename(&temp_path, &final_path).or_else(|_| {
        // Cross-device or racing rename: fall back to copy + remove.
        fs::copy(&temp_path, &final_path).map(|_| ()).map_err(|e| {
            format!("发布解密媒体缓存失败: {e}")
        })
    })?;
    let _ = fs::remove_file(&temp_path);
    prune_cache(cache_dir, &final_path);
    Ok(final_path)
}

/// Convenience identity builder for callers: URL + key bytes.
pub fn cache_identity(url: &str, key: &[u8; 16]) -> String {
    format!("{}\n{}", url, hex::encode(key))
}

/// Download a CENC-encrypted media URL through the host HTTP client and
/// decrypt it into the shared cache. Returns the local plaintext MP4 path.
pub fn fetch_and_decrypt_to_cache(
    cache_dir: &Path,
    url: &str,
    headers: &[(String, String)],
    raw_key: &str,
) -> Result<PathBuf, String> {
    fetch_and_decrypt_to_cache_with_proxy(
        cache_dir,
        url,
        headers,
        raw_key,
        &vbox_core::net::ProxyOverride::default(),
    )
}

/// 与 [`fetch_and_decrypt_to_cache`] 相同，但按插件级代理覆盖出网。
pub fn fetch_and_decrypt_to_cache_with_proxy(
    cache_dir: &Path,
    url: &str,
    headers: &[(String, String)],
    raw_key: &str,
    proxy: &vbox_core::net::ProxyOverride,
) -> Result<PathBuf, String> {
    let key = parse_decrypt_key(raw_key)?;
    fs::create_dir_all(cache_dir).map_err(|e| format!("创建媒体缓存目录失败: {e}"))?;
    let identity = cache_identity(url, &key);
    let final_path = cache_file_path(cache_dir, &identity);
    if fs::metadata(&final_path)
        .map(|meta| meta.len() > 0)
        .unwrap_or(false)
    {
        return Ok(final_path);
    }
    let temp_path = cache_dir.join(format!("fetch-{}.tmp", unique_suffix()));
    let downloaded = (|| -> Result<(), String> {
        use std::io::{Read as _, Write as _};
        let mut default_headers = reqwest::header::HeaderMap::new();
        for (name, value) in headers {
            if let (Ok(header_name), Ok(header_value)) = (
                reqwest::header::HeaderName::from_bytes(name.as_bytes()),
                reqwest::header::HeaderValue::from_str(value),
            ) {
                default_headers.insert(header_name, header_value);
            }
        }
        let builder = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(300))
            .default_headers(default_headers);
        let client = vbox_core::net::apply_network_override(builder, proxy)
            .build()
            .map_err(|e| format!("创建媒体下载客户端失败: {e}"))?;
        let mut response = client
            .get(url)
            .send()
            .map_err(|e| format!("下载加密媒体失败: {e}"))?;
        if !response.status().is_success() {
            return Err(format!(
                "下载加密媒体失败: HTTP {}",
                response.status().as_u16()
            ));
        }
        if let Some(len) = response.content_length() {
            if len > MAX_MEDIA_BYTES {
                return Err("媒体文件过大，无法解密".to_string());
            }
        }
        let mut file = File::create(&temp_path)
            .map_err(|e| format!("创建媒体临时文件失败: {e}"))?;
        let mut written = 0u64;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = response
                .read(&mut buf)
                .map_err(|e| format!("读取加密媒体失败: {e}"))?;
            if n == 0 {
                break;
            }
            written = written.saturating_add(n as u64);
            if written > MAX_MEDIA_BYTES {
                return Err("媒体文件过大，无法解密".to_string());
            }
            file.write_all(&buf[..n])
                .map_err(|e| format!("写入媒体临时文件失败: {e}"))?;
        }
        file.flush()
            .map_err(|e| format!("写入媒体临时文件失败: {e}"))?;
        if written == 0 {
            return Err("加密媒体为空".to_string());
        }
        Ok(())
    })();
    if let Err(err) = downloaded {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    let result = decrypt_to_cache(cache_dir, &identity, &temp_path, &key);
    let _ = fs::remove_file(&temp_path);
    result
}

/* ---------------- tests ---------------- */

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vbox-cenc-{name}-{}", unique_suffix()));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    fn fixture() -> serde_json::Value {
        serde_json::from_str(include_str!("../tests/fixtures/cenc_fixture.json")).unwrap()
    }

    fn b64_decode(value: &str) -> Vec<u8> {
        base64::engine::general_purpose::STANDARD.decode(value).unwrap()
    }

    #[test]
    fn unwraps_spade_vectors() {
        let vectors = [
            (
                "93bc1df253ba1bf7618b19c448b806f64d810afc45b715fe5eb925f26cbf12f541ba098282",
                "287216bfa89e662a0f748120c305e199",
            ),
            (
                "a1bc2ff164b91df04dbf00f17dba00f47cbb35c27b922aec67a628eb52972fdc7ea036a7a7",
                "d742b28967e4e6c92b699f4375add27f",
            ),
            (
                "9cbc12fb588721cd69b739f977b70be7429c08e074990ec847843dcc738638cf76b33ebcbc",
                "113fb30d9767d80e3edbb905b052204f",
            ),
            (
                "a3bc2df760ba2bc27b8b34c04a8907f557be19f249be35c748ba03f64fbc1ff161ba29a2a2",
                "b5674a8384f25d757585dadf343274d5",
            ),
            (
                "9cbc12f45aba11f76fb814f444bd15f459b225cb5e8c15dd459a0fd170ac0ad358aa108b8b",
                "121846f9d5829130ebc0397023feaf8c",
            ),
        ];
        for (spade_hex, expected_key) in vectors {
            let raw = hex::decode(spade_hex).unwrap();
            let spade_b64 = base64::engine::general_purpose::STANDARD.encode(raw);
            let key = unwrap_spade_key(&spade_b64).unwrap();
            assert_eq!(hex::encode(key), expected_key);
        }
        let fixture = fixture();
        let key = unwrap_spade_key(fixture["spadeA"].as_str().unwrap()).unwrap();
        assert_eq!(hex::encode(key), fixture["keyHex"].as_str().unwrap());
    }

    #[test]
    fn parses_decrypt_key_forms() {
        let hex_key = "a1b2c3d4e5f60718293a4b5c6d7e8f90";
        let expected = hex::decode(hex_key).unwrap();
        assert_eq!(parse_decrypt_key(hex_key).unwrap().as_slice(), expected.as_slice());
        let b64 = base64::engine::general_purpose::STANDARD.encode(&expected);
        assert_eq!(parse_decrypt_key(&b64).unwrap().as_slice(), expected.as_slice());
        let spade = fixture()["spadeA"].as_str().unwrap().to_string();
        assert_eq!(parse_decrypt_key(&spade).unwrap().as_slice(), expected.as_slice());
        assert!(parse_decrypt_key("not-a-key").is_err());
    }

    #[test]
    fn decrypts_fixture_to_plain_samples() {
        let fx = fixture();
        let dir = temp_dir("decrypt");
        let enc_path = dir.join("enc.mp4");
        let out_path = dir.join("plain.mp4");
        let enc = b64_decode(fx["encryptedMp4Base64"].as_str().unwrap());
        fs::write(&enc_path, &enc).unwrap();
        let key = parse_decrypt_key(fx["keyHex"].as_str().unwrap()).unwrap();
        decrypt_file(&enc_path, &out_path, &key).unwrap();

        let out = fs::read(&out_path).unwrap();
        assert!(out.len() < enc.len());
        // No encryption signalling left.
        for needle in [b"sinf".as_slice(), b"senc", b"tenc", b"enca", b"encv"] {
            assert!(!out.windows(needle.len()).any(|w| w == needle), "leftover {:?}", needle);
        }
        assert!(out.windows(4).any(|w| w == b"hvc1"));
        // Verify sample payload restored from the fixture's plain samples.
        let moov_pos = out.windows(4).position(|w| w == b"moov").unwrap();
        let _ = moov_pos;
        let top = parse_boxes(&View::whole(&out), 0, out.len() as u64);
        let moov = top.iter().find(|b| &b.kind == b"moov").unwrap();
        let stbl = {
            let trak = moov.children.iter().find(|b| &b.kind == b"trak").unwrap();
            let mdia = trak.child(b"mdia").unwrap();
            let minf = mdia.child(b"minf").unwrap();
            minf.child(b"stbl").unwrap().clone()
        };
        let analysis = analyze_encrypted_tracks(&View::whole(&out));
        // The stripped file has no senc/tenc, so parse sample table manually via sizes.
        let sizes_blob = stbl.child(b"stsz").unwrap();
        let stco_blob = stbl.child(b"stco").unwrap();
        let view = View::whole(&out);
        let sz_p = sizes_blob.payload_start() + 4;
        let count = view.u32(sz_p + 4) as usize;
        assert_eq!(count, 2);
        let chunk = view.u32(stco_blob.payload_start() + 4 + 4) as usize;
        let mut offset = chunk;
        let plains: Vec<Vec<u8>> = fx["plainSamplesBase64"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| b64_decode(v.as_str().unwrap()))
            .collect();
        for (i, plain) in plains.iter().enumerate() {
            let size = view.u32(sz_p + 8 + i as u64 * 4) as usize;
            assert_eq!(&out[offset..offset + size], plain.as_slice(), "sample {i}");
            assert!(avcc_self_ok(plain));
            offset += size;
        }
        assert!(analysis.is_ok()); // parsed tracks exist even without senc
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_wrong_key_and_tail_moov() {
        let fx = fixture();
        let dir = temp_dir("reject");
        let enc_path = dir.join("enc.mp4");
        fs::write(&enc_path, b64_decode(fx["encryptedMp4Base64"].as_str().unwrap())).unwrap();
        let out_path = dir.join("bad.mp4");
        let wrong = [0x5au8; 16];
        assert!(decrypt_file(&enc_path, &out_path, &wrong).is_err());
        assert!(!out_path.exists());

        let tail_path = dir.join("tail.mp4");
        fs::write(&tail_path, b64_decode(fx["tailMoovMp4Base64"].as_str().unwrap())).unwrap();
        let key = parse_decrypt_key(fx["keyHex"].as_str().unwrap()).unwrap();
        assert!(decrypt_file(&tail_path, &out_path, &key).is_err());
        assert!(!out_path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_reuses_decrypted_file() {
        let fx = fixture();
        let dir = temp_dir("cache");
        let enc_path = dir.join("enc.mp4");
        fs::write(&enc_path, b64_decode(fx["encryptedMp4Base64"].as_str().unwrap())).unwrap();
        let key = parse_decrypt_key(fx["keyHex"].as_str().unwrap()).unwrap();
        let cache = dir.join("cache");
        let first = decrypt_to_cache(&cache, "id-1", &enc_path, &key).unwrap();
        let first_len = fs::metadata(&first).unwrap().len();
        let second = decrypt_to_cache(&cache, "id-1", &enc_path, &key).unwrap();
        assert_eq!(first, second);
        assert_eq!(fs::metadata(&second).unwrap().len(), first_len);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fetches_and_decrypts_remote_fixture() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpListener;
        let fx = fixture();
        let payload = b64_decode(fx["encryptedMp4Base64"].as_str().unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request);
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            stream.write_all(header.as_bytes()).unwrap();
            stream.write_all(&payload).unwrap();
        });
        let dir = temp_dir("fetch-cache");
        let cache = dir.join("cache");
        let url = format!("http://{addr}/encrypted.mp4");
        let first =
            fetch_and_decrypt_to_cache(&cache, &url, &[], fx["spadeA"].as_str().unwrap()).unwrap();
        let bytes = fs::read(&first).unwrap();
        assert!(bytes.windows(4).any(|w| w == b"hvc1"));
        assert!(!bytes.windows(4).any(|w| w == b"senc"));
        // Second call must hit the cache without another network request.
        let second =
            fetch_and_decrypt_to_cache(&cache, &url, &[], fx["spadeA"].as_str().unwrap()).unwrap();
        assert_eq!(first, second);
        server.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
