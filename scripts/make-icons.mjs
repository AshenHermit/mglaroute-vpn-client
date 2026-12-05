// One-shot: convert the 32x32 4-bit ICO in src-tauri/icons into the PNG set
// Tauri needs for Linux bundling. No external deps: ICO parsing, BMP row
// decode and PNG encode are done by hand.
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";

const DIR = path.resolve("apps/desktop/src-tauri/icons");
const ico = fs.readFileSync(path.join(DIR, "icon.ico"));

// --- ICO header ---
const count = ico.readUInt16LE(4);
if (count < 1) throw new Error("no images in ico");
const entry = 6; // first ICONDIRENTRY
const width = ico[entry] === 0 ? 256 : ico[entry];
const height = ico[entry + 1] === 0 ? 256 : ico[entry + 1];
const size = ico.readUInt32LE(entry + 8);
const offset = ico.readUInt32LE(entry + 12);
const bmp = ico.subarray(offset, offset + size);

// --- BITMAPINFOHEADER ---
const headerSize = bmp.readUInt32LE(0);
const bpp = bmp.readUInt16LE(14);
const paletteCount = bmp.readUInt32LE(32) || (bpp <= 8 ? 1 << bpp : 0);
const paletteStart = 14 + headerSize;
const palette = [];
for (let i = 0; i < paletteCount; i += 1) {
  const p = paletteStart + i * 4;
  palette.push([bmp[p + 2], bmp[p + 1], bmp[p], 255]); // BGRX -> RGB
}
const pixelStart = paletteStart + paletteCount * 4;

// Rows are bottom-up, padded to 4 bytes.
const rowBytes = Math.floor((bpp * width + 31) / 32) * 4;
const rgba = Buffer.alloc(width * height * 4);
const xorOffset = pixelStart;

for (let y = 0; y < height; y += 1) {
  const srcRow = xorOffset + (height - 1 - y) * rowBytes;
  for (let x = 0; x < width; x += 1) {
    let color;
    if (bpp === 4) {
      const byte = bmp[srcRow + (x >> 1)];
      const index = x % 2 === 0 ? byte >> 4 : byte & 0x0f;
      color = palette[index] ?? [0, 0, 0, 255];
    } else if (bpp === 8) {
      color = palette[bmp[srcRow + x]] ?? [0, 0, 0, 255];
    } else if (bpp === 32) {
      const p = srcRow + x * 4;
      color = [bmp[p + 2], bmp[p + 1], bmp[p], 255];
    } else if (bpp === 24) {
      const p = srcRow + x * 3;
      color = [bmp[p + 2], bmp[p + 1], bmp[p], 255];
    } else {
      throw new Error(`unsupported bpp ${bpp}`);
    }
    const o = (y * width + x) * 4;
    rgba[o] = color[0];
    rgba[o + 1] = color[1];
    rgba[o + 2] = color[2];
    rgba[o + 3] = color[3];
  }
}

// --- AND mask: 1 = transparent (4-bit icons keep the mask) ---
const maskStart = xorOffset + rowBytes * height;
if (maskStart + rowBytes * height <= bmp.length) {
  const maskRowBytes = Math.floor((width + 31) / 32) * 4;
  for (let y = 0; y < height; y += 1) {
    const srcRow = maskStart + (height - 1 - y) * maskRowBytes;
    for (let x = 0; x < width; x += 1) {
      const bit = (bmp[srcRow + (x >> 3)] >> (7 - (x % 8))) & 1;
      if (bit === 1) rgba[(y * width + x) * 4 + 3] = 0;
    }
  }
}

// --- nearest-neighbour resize ---
function scale(size) {
  const out = Buffer.alloc(size * size * 4);
  for (let y = 0; y < size; y += 1) {
    for (let x = 0; x < size; x += 1) {
      const sx = Math.min(width - 1, Math.floor((x * width) / size));
      const sy = Math.min(height - 1, Math.floor((y * height) / size));
      const s = (sy * width + sx) * 4;
      const d = (y * size + x) * 4;
      out[d] = rgba[s];
      out[d + 1] = rgba[s + 1];
      out[d + 2] = rgba[s + 2];
      out[d + 3] = rgba[s + 3];
    }
  }
  return out;
}

// --- PNG encode (RGBA, 8 bit, filter 0) ---
const CRC_TABLE = (() => {
  const table = new Int32Array(256);
  for (let n = 0; n < 256; n += 1) {
    let c = n;
    for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c;
  }
  return table;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (const byte of buf) c = CRC_TABLE[(c ^ byte) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body));
  return Buffer.concat([len, body, crc]);
}

function png(pixels, size) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // RGBA
  const raw = Buffer.alloc((size * 4 + 1) * size);
  for (let y = 0; y < size; y += 1) {
    raw[y * (size * 4 + 1)] = 0;
    pixels.copy(raw, y * (size * 4 + 1) + 1, y * size * 4, (y + 1) * size * 4);
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", zlib.deflateSync(raw, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

const outputs = [
  ["32x32.png", 32],
  ["128x128.png", 128],
  ["128x128@2x.png", 256],
  ["icon.png", 512],
];
for (const [name, size] of outputs) {
  fs.writeFileSync(path.join(DIR, name), png(scale(size), size));
  console.log(`wrote ${name} (${size}x${size})`);
}
