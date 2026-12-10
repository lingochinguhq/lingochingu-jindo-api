import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateSync } from "node:zlib";

/**
 * Pure-Node/Bun PNG encoder that renders crisp anti-aliased Jindo extension icons
 * (rounded obsidian badge with warm Korean-inspired amber/coral translation emblem).
 */
const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) {
      c = (c & 1) !== 0 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(buf: Uint8Array): number {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = CRC_TABLE[(c ^ buf[i]!) & 0xff]! ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type: string, data: Uint8Array): Uint8Array {
  const chunk = new Uint8Array(12 + data.length);
  const view = new DataView(chunk.buffer);
  view.setUint32(0, data.length, false);
  for (let i = 0; i < 4; i++) {
    chunk[4 + i] = type.charCodeAt(i);
  }
  chunk.set(data, 8);
  const crc = crc32(chunk.subarray(4, 8 + data.length));
  view.setUint32(8 + data.length, crc, false);
  return chunk;
}

function encodePng(width: number, height: number, rgba: Uint8Array): Uint8Array {
  const signature = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]);

  const ihdr = new Uint8Array(13);
  const ihdrView = new DataView(ihdr.buffer);
  ihdrView.setUint32(0, width, false);
  ihdrView.setUint32(4, height, false);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // RGBA
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;

  const stride = width * 4 + 1;
  const raw = new Uint8Array(stride * height);
  for (let y = 0; y < height; y++) {
    raw[y * stride] = 0; // filter: None
    raw.set(rgba.subarray(y * width * 4, (y + 1) * width * 4), y * stride + 1);
  }

  const compressed = deflateSync(raw, { level: 9 });
  const parts = [
    signature,
    pngChunk("IHDR", ihdr),
    pngChunk("IDAT", new Uint8Array(compressed)),
    pngChunk("IEND", new Uint8Array(0)),
  ];

  const total = parts.reduce((acc, p) => acc + p.length, 0);
  const out = new Uint8Array(total);
  let offset = 0;
  for (const part of parts) {
    out.set(part, offset);
    offset += part.length;
  }
  return out;
}

function sdRoundedBox(px: number, py: number, bx: number, by: number, r: number): number {
  const qx = Math.abs(px) - bx + r;
  const qy = Math.abs(py) - by + r;
  return Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) - r;
}

function sdSegment(px: number, py: number, ax: number, ay: number, bx: number, by: number): number {
  const pax = px - ax;
  const pay = py - ay;
  const bax = bx - ax;
  const bay = by - ay;
  const h = Math.max(0, Math.min(1, (pax * bax + pay * bay) / (bax * bax + bay * bay)));
  return Math.hypot(pax - bax * h, pay - bay * h);
}

function clamp01(v: number): number {
  return Math.max(0, Math.min(1, v));
}

function renderIcon(size: number): Uint8Array {
  const rgba = new Uint8Array(size * size * 4);
  const samples = 4; // 4x4 supersampling for crisp edges at 16px..128px

  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      let rAcc = 0;
      let gAcc = 0;
      let bAcc = 0;
      let aAcc = 0;

      for (let sy = 0; sy < samples; sy++) {
        for (let sx = 0; sx < samples; sx++) {
          const u = ((x + (sx + 0.5) / samples) / size) * 2 - 1;
          const v = ((y + (sy + 0.5) / samples) / size) * 2 - 1;

          // Rounded square badge
          const dBg = sdRoundedBox(u, v, 0.92, 0.92, 0.42);
          if (dBg > 0) {
            continue;
          }

          // Subtle diagonal obsidian-to-indigo background gradient
          const grad = clamp01((u + v + 2) * 0.25);
          let r = 18 + grad * 14;
          let g = 21 + grad * 16;
          let b = 30 + grad * 26;

          // Subtle inner highlight border
          if (dBg > -0.055) {
            r += 24;
            g += 28;
            b += 40;
          }

          // Stylized Jindo "J" + spark emblem in warm amber-coral
          const stroke = 0.145;
          const dStem = sdSegment(u, v, 0.18, -0.44, 0.18, 0.2);
          // Bottom hook of J: circular arc centered at (-0.12, 0.2), radius 0.30, bottom half
          const arcCx = -0.12;
          const arcCy = 0.2;
          const arcR = 0.3;
          let dHook = Math.abs(Math.hypot(u - arcCx, v - arcCy) - arcR);
          if (v < arcCy) {
            dHook = Math.min(
              Math.hypot(u - (arcCx - arcR), v - arcCy),
              Math.hypot(u - (arcCx + arcR), v - arcCy),
            );
          }
          const dCap = sdSegment(u, v, -0.12, -0.44, 0.42, -0.44);
          const dJ = Math.min(dStem, dHook, dCap) - stroke;

          // Contextual spark dot (representing language bridge) at top-left
          const dDot = Math.hypot(u - -0.36, v - -0.24) - 0.125;

          if (dJ <= 0) {
            const t = clamp01((v + 0.55) / 1.15);
            r = 255;
            g = 176 - t * 66;
            b = 82 - t * 14;
          } else if (dDot <= 0) {
            r = 96;
            g = 218;
            b = 188;
          }

          rAcc += r;
          gAcc += g;
          bAcc += b;
          aAcc += 255;
        }
      }

      const denom = samples * samples;
      const idx = (y * size + x) * 4;
      if (aAcc > 0) {
        const cov = aAcc / (255 * denom);
        rgba[idx] = Math.round(rAcc / (cov * denom));
        rgba[idx + 1] = Math.round(gAcc / (cov * denom));
        rgba[idx + 2] = Math.round(bAcc / (cov * denom));
        rgba[idx + 3] = Math.round(aAcc / denom);
      }
    }
  }

  return encodePng(size, size, rgba);
}

export function generateExtensionIcons(outDir: string): void {
  mkdirSync(outDir, { recursive: true });
  for (const size of [16, 32, 48, 128]) {
    const png = renderIcon(size);
    writeFileSync(resolve(outDir, `icon-${size}.png`), png);
  }
}

const currentFile = fileURLToPath(import.meta.url);
if (process.argv[1] && resolve(process.argv[1]) === currentFile) {
  const iconsDir = resolve(dirname(currentFile), "../public/icons");
  generateExtensionIcons(iconsDir);
  console.log(`Generated extension icons in ${iconsDir}`);
}
