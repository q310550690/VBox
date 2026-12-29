// VBox plugin SDK crypto bundle entry.
// Built by scripts/build-plugin-crypto.mjs into src-tauri/src/plugin_crypto.js,
// then injected into every plugin iframe so `vbox.crypto` is fully synchronous
// (no postMessage round-trip — signing code performs hundreds of hashes).
import { md5 } from '@noble/hashes/legacy.js'
import { hmac } from '@noble/hashes/hmac.js'
import { sha256, sha512 } from '@noble/hashes/sha2.js'
import { cbc, ecb } from '@noble/ciphers/aes.js'
import { gzipSync as fflateGzip, gunzipSync as fflateGunzip } from 'fflate'
import { Buffer } from 'buffer'

const SM3_IV = [
  0x7380166f, 0x4914b2b9, 0x172442d7, 0xda8a0600,
  0xa96f30bc, 0x163138aa, 0xe38dee4d, 0xb0fb0e4e,
]

function rol32(x, n) {
  return ((x << n) | (x >>> (32 - n))) >>> 0
}

// SM3 (GB/T 32905-2016), synchronous, returns a Buffer.
function sm3(input) {
  const buf = Buffer.from(input)
  const bitLength = buf.length * 8
  let padded = Buffer.concat([buf, Buffer.from([0x80])])
  while (padded.length % 64 !== 56) padded = Buffer.concat([padded, Buffer.from([0])])
  const tail = Buffer.alloc(8)
  tail.writeUInt32BE(Math.floor(bitLength / 4294967296), 0)
  tail.writeUInt32BE(bitLength >>> 0, 4)
  padded = Buffer.concat([padded, tail])

  const p0 = (x) => (x ^ rol32(x, 9) ^ rol32(x, 17)) >>> 0
  const p1 = (x) => (x ^ rol32(x, 15) ^ rol32(x, 23)) >>> 0
  const w = new Array(68)
  const wp = new Array(64)
  let v = SM3_IV.slice()

  for (let offset = 0; offset < padded.length; offset += 64) {
    let j
    for (j = 0; j < 16; j++) w[j] = padded.readUInt32BE(offset + j * 4)
    for (j = 16; j < 68; j++) {
      w[j] = (p1(w[j - 16] ^ w[j - 9] ^ rol32(w[j - 3], 15)) ^ rol32(w[j - 13], 7) ^ w[j - 6]) >>> 0
    }
    for (j = 0; j < 64; j++) wp[j] = (w[j] ^ w[j + 4]) >>> 0

    let a = v[0], b = v[1], c = v[2], d = v[3]
    let e = v[4], f = v[5], g = v[6], h = v[7]
    for (j = 0; j < 64; j++) {
      const t = j < 16 ? 0x79cc4519 : 0x7a879d8a
      const ff = j < 16 ? a ^ b ^ c : (a & b) | (a & c) | (b & c)
      const gg = j < 16 ? e ^ f ^ g : (e & f) | (~e & g)
      const ss1 = rol32((rol32(a, 12) + e + rol32(t, j)) >>> 0, 7)
      const ss2 = (ss1 ^ rol32(a, 12)) >>> 0
      const tt1 = (ff + d + ss2 + wp[j]) >>> 0
      const tt2 = (gg + h + ss1 + w[j]) >>> 0
      d = c
      c = rol32(b, 9)
      b = a
      a = tt1
      h = g
      g = rol32(f, 19)
      f = e
      e = p0(tt2)
    }
    v = [
      (v[0] ^ a) >>> 0, (v[1] ^ b) >>> 0, (v[2] ^ c) >>> 0, (v[3] ^ d) >>> 0,
      (v[4] ^ e) >>> 0, (v[5] ^ f) >>> 0, (v[6] ^ g) >>> 0, (v[7] ^ h) >>> 0,
    ]
  }
  const out = Buffer.alloc(32)
  for (let k = 0; k < 8; k++) out.writeUInt32BE(v[k], k * 4)
  return out
}

function asBytes(value) {
  if (value instanceof Uint8Array) return value
  if (typeof ArrayBuffer !== 'undefined' && value instanceof ArrayBuffer) {
    return new Uint8Array(value)
  }
  if (typeof value === 'string') return new TextEncoder().encode(value)
  return new Uint8Array(0)
}

function randomBytes(count) {
  const n = Math.max(0, Math.min(1 << 20, Math.floor(Number(count) || 0)))
  const bytes = new Uint8Array(n)
  if (!globalThis.crypto || typeof globalThis.crypto.getRandomValues !== 'function') {
    throw new Error('secure random source unavailable')
  }
  globalThis.crypto.getRandomValues(bytes)
  return Buffer.from(bytes)
}

function gzipSync(data, options) {
  const level = options && options.level != null ? options.level : 6
  return Buffer.from(fflateGzip(asBytes(data), { level }))
}

function gunzipSync(data) {
  return Buffer.from(fflateGunzip(asBytes(data)))
}

function aesCbcEncryptNoPad(key, iv, data) {
  const cipher = cbc(asBytes(key), asBytes(iv), { disablePadding: true })
  return Buffer.from(cipher.encrypt(asBytes(data)))
}

function aesCbcDecryptNoPad(key, iv, data) {
  const cipher = cbc(asBytes(key), asBytes(iv), { disablePadding: true })
  return Buffer.from(cipher.decrypt(asBytes(data)))
}

function aesEcbEncryptNoPad(key, data) {
  const cipher = ecb(asBytes(key), { disablePadding: true })
  return Buffer.from(cipher.encrypt(asBytes(data)))
}

function aesEcbDecryptNoPad(key, data) {
  const cipher = ecb(asBytes(key), { disablePadding: true })
  return Buffer.from(cipher.decrypt(asBytes(data)))
}

function hmacSha256(key, data) {
  return Buffer.from(hmac(sha256, asBytes(key), asBytes(data)))
}

function base64Encode(data) {
  return Buffer.from(asBytes(data)).toString('base64')
}

function base64Decode(text) {
  return Buffer.from(String(text == null ? '' : text), 'base64')
}

function hexEncode(data) {
  return Buffer.from(asBytes(data)).toString('hex')
}

function hexDecode(text) {
  return Buffer.from(String(text == null ? '' : text), 'hex')
}

function uuid() {
  const b = randomBytes(16)
  b[6] = (b[6] & 15) | 64
  b[8] = (b[8] & 63) | 128
  return b.toString('hex').replace(
    /^(.{8})(.{4})(.{4})(.{4})(.{12}).*$/,
    '$1-$2-$3-$4-$5',
  )
}

function le32(n) {
  const b = Buffer.alloc(4)
  b.writeUInt32LE(n >>> 0, 0)
  return b
}

// Preserve 16+ digit integer precision when parsing JSON (device/video IDs).
function parseExactJSON(text) {
  return JSON.parse(
    String(text).replace(
      /"(?:[^"\\]|\\[\s\S])*"|-?[0-9]+(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?/g,
      (token) => (/^-?[0-9]{16,}$/.test(token) ? '"' + token + '"' : token),
    ),
  )
}

globalThis.__VBOX_CRYPTO_IMPL__ = {
  Buffer,
  md5: (d) => Buffer.from(md5(asBytes(d))),
  sha256: (d) => Buffer.from(sha256(asBytes(d))),
  sha512: (d) => Buffer.from(sha512(asBytes(d))),
  sm3,
  aesCbcEncryptNoPad,
  aesCbcDecryptNoPad,
  aesEcbEncryptNoPad,
  aesEcbDecryptNoPad,
  hmacSha256,
  gzipSync,
  gunzipSync,
  randomBytes,
  base64Encode,
  base64Decode,
  hexEncode,
  hexDecode,
  uuid,
  le32,
  parseExactJSON,
}
