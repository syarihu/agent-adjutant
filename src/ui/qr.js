/* ── Minimal ISO/IEC 18004 QR Code encoder (Byte mode, EC Level M, versions 1–10) ──
   Pure, dependency-free SVG renderer used by the phone panel for wireless debugging pairing
   and the board URL. Runs under `node --test` (`src/ui/tests/qr.test.js`). */

/* [version]: [dataCodewords, ecPerBlock, numBlocksGroup1, dataPerBlockGroup1, numBlocksGroup2, dataPerBlockGroup2, alignCenters] */
const QR_M_TABLE = {
  1:  [16,  10, 1, 16, 0, 0, []],
  2:  [28,  16, 1, 28, 0, 0, [6, 18]],
  3:  [44,  26, 1, 44, 0, 0, [6, 22]],
  4:  [64,  18, 2, 32, 0, 0, [6, 26]],
  5:  [86,  24, 2, 43, 0, 0, [6, 30]],
  6:  [108, 16, 4, 27, 0, 0, [6, 34]],
  7:  [124, 18, 4, 31, 0, 0, [6, 22, 38]],
  8:  [154, 22, 2, 38, 2, 39, [6, 24, 42]],
  9:  [182, 22, 3, 36, 2, 37, [6, 26, 46]],
  10: [216, 26, 4, 43, 1, 44, [6, 28, 50]],
};

/* Version information BCH(18,6) for versions 7–10. */
const QR_VERSION_INFO = {
  7: 0x07c94,
  8: 0x085bc,
  9: 0x09a99,
  10: 0x0a4d3,
};

/* Format information BCH(15,5) masked with 0x5412 for EC level M (00) and masks 0–7. */
const QR_FORMAT_M = [
  0x5412, 0x5125, 0x5e7c, 0x5b4b, 0x45f9, 0x40ce, 0x4f97, 0x4aa0,
];

const QR_GF_EXP = new Uint8Array(512);
const QR_GF_LOG = new Uint8Array(256);
(() => {
  let x = 1;
  for (let i = 0; i < 255; i++) {
    QR_GF_EXP[i] = x;
    QR_GF_LOG[x] = i;
    x <<= 1;
    if (x & 0x100) x ^= 0x11d;
  }
  for (let i = 255; i < 512; i++) QR_GF_EXP[i] = QR_GF_EXP[i - 255];
})();

function qrGfMul(a, b) {
  return a === 0 || b === 0 ? 0 : QR_GF_EXP[QR_GF_LOG[a] + QR_GF_LOG[b]];
}

function qrRsGenPoly(degree) {
  let poly = [1];
  for (let i = 0; i < degree; i++) {
    const next = new Array(poly.length + 1).fill(0);
    const factor = QR_GF_EXP[i];
    for (let j = 0; j < poly.length; j++) {
      next[j] ^= poly[j];
      next[j + 1] ^= qrGfMul(poly[j], factor);
    }
    poly = next;
  }
  return poly;
}

function qrRsEncode(data, ecLen) {
  const gen = qrRsGenPoly(ecLen);
  const rem = new Uint8Array(ecLen);
  for (const byte of data) {
    const lead = byte ^ rem[0];
    for (let i = 0; i < ecLen - 1; i++) rem[i] = rem[i + 1];
    rem[ecLen - 1] = 0;
    if (lead !== 0) {
      for (let i = 0; i < ecLen; i++) rem[i] ^= qrGfMul(gen[i + 1], lead);
    }
  }
  return rem;
}

function qrPickVersion(byteLen) {
  for (let v = 1; v <= 10; v++) {
    const countBits = v <= 9 ? 8 : 16;
    const totalBits = QR_M_TABLE[v][0] * 8;
    if (4 + countBits + byteLen * 8 <= totalBits) return v;
  }
  return 0;
}

function qrEncodeCodewords(bytes, version) {
  const [dataLen, ecLen, b1, d1, b2, d2] = QR_M_TABLE[version];
  const bits = [];
  const push = (val, n) => {
    for (let i = n - 1; i >= 0; i--) bits.push((val >> i) & 1);
  };
  push(0b0100, 4); // Byte mode
  push(bytes.length, version <= 9 ? 8 : 16);
  for (const b of bytes) push(b, 8);
  const maxBits = dataLen * 8;
  const term = Math.min(4, maxBits - bits.length);
  for (let i = 0; i < term; i++) bits.push(0);
  while (bits.length % 8 !== 0) bits.push(0);

  const data = new Uint8Array(dataLen);
  for (let i = 0; i < bits.length / 8; i++) {
    let v = 0;
    for (let j = 0; j < 8; j++) v = (v << 1) | bits[i * 8 + j];
    data[i] = v;
  }
  const pads = [0xec, 0x11];
  for (let i = bits.length / 8, p = 0; i < dataLen; i++, p ^= 1) data[i] = pads[p];

  const dataBlocks = [];
  const ecBlocks = [];
  let off = 0;
  for (let i = 0; i < b1; i++) {
    const blk = data.slice(off, off + d1);
    off += d1;
    dataBlocks.push(blk);
    ecBlocks.push(qrRsEncode(blk, ecLen));
  }
  for (let i = 0; i < b2; i++) {
    const blk = data.slice(off, off + d2);
    off += d2;
    dataBlocks.push(blk);
    ecBlocks.push(qrRsEncode(blk, ecLen));
  }

  const out = [];
  const maxD = Math.max(d1, d2);
  for (let i = 0; i < maxD; i++) {
    for (const blk of dataBlocks) if (i < blk.length) out.push(blk[i]);
  }
  for (let i = 0; i < ecLen; i++) {
    for (const blk of ecBlocks) out.push(blk[i]);
  }
  return out;
}

function qrMaskBit(mask, r, c) {
  switch (mask) {
    case 0: return (r + c) % 2 === 0;
    case 1: return r % 2 === 0;
    case 2: return c % 3 === 0;
    case 3: return (r + c) % 3 === 0;
    case 4: return (Math.floor(r / 2) + Math.floor(c / 3)) % 2 === 0;
    case 5: return ((r * c) % 2) + ((r * c) % 3) === 0;
    case 6: return (((r * c) % 2) + ((r * c) % 3)) % 2 === 0;
    case 7: return (((r + c) % 2) + ((r * c) % 3)) % 2 === 0;
    default: return false;
  }
}

function qrBuildBase(version) {
  const size = 17 + version * 4;
  const mod = Array.from({ length: size }, () => new Uint8Array(size));
  const func = Array.from({ length: size }, () => new Uint8Array(size));
  const set = (r, c, dark) => {
    mod[r][c] = dark ? 1 : 0;
    func[r][c] = 1;
  };
  const finder = (tr, tc) => {
    for (let r = -1; r <= 7; r++) {
      for (let c = -1; c <= 7; c++) {
        const rr = tr + r;
        const cc = tc + c;
        if (rr < 0 || cc < 0 || rr >= size || cc >= size) continue;
        const dark = (r >= 0 && r <= 6 && c >= 0 && c <= 6)
          && (r === 0 || r === 6 || c === 0 || c === 6 || (r >= 2 && r <= 4 && c >= 2 && c <= 4));
        set(rr, cc, dark);
      }
    }
  };
  finder(0, 0);
  finder(0, size - 7);
  finder(size - 7, 0);

  // Alignment patterns (placed before timing patterns so v7–10 edge centers on row/col 6 are not skipped).
  const centers = QR_M_TABLE[version][6];
  for (const cr of centers) {
    for (const cc of centers) {
      if (func[cr][cc]) continue;
      for (let r = -2; r <= 2; r++) {
        for (let c = -2; c <= 2; c++) {
          const dark = Math.max(Math.abs(r), Math.abs(c)) !== 1;
          set(cr + r, cc + c, dark);
        }
      }
    }
  }

  // Timing patterns
  for (let i = 8; i < size - 8; i++) {
    set(6, i, i % 2 === 0);
    set(i, 6, i % 2 === 0);
  }

  // Reserve format info areas and dark module
  for (let i = 0; i < 9; i++) {
    if (i !== 6) {
      func[8][i] = 1;
      func[i][8] = 1;
    }
  }
  for (let i = 0; i < 8; i++) {
    func[8][size - 1 - i] = 1;
    func[size - 1 - i][8] = 1;
  }
  set(size - 8, 8, true);

  // Version info (versions 7+)
  const vInfo = QR_VERSION_INFO[version];
  if (vInfo) {
    for (let i = 0; i < 18; i++) {
      const bit = (vInfo >> i) & 1;
      const a = size - 11 + (i % 3);
      const b = Math.floor(i / 3);
      set(b, a, bit === 1);
      set(a, b, bit === 1);
    }
  }
  return { size, mod, func };
}

function qrPlaceData(size, mod, func, codewords) {
  let bitIdx = 0;
  const totalBits = codewords.length * 8;
  let up = true;
  for (let col = size - 1; col >= 1; col -= 2) {
    if (col === 6) col--;
    for (let i = 0; i < size; i++) {
      const r = up ? size - 1 - i : i;
      for (let dx = 0; dx < 2; dx++) {
        const c = col - dx;
        if (func[r][c]) continue;
        let bit = 0;
        if (bitIdx < totalBits) {
          bit = (codewords[bitIdx >> 3] >> (7 - (bitIdx & 7))) & 1;
          bitIdx++;
        }
        mod[r][c] = bit;
      }
    }
    up = !up;
  }
}

function qrApplyFormat(size, mod, mask) {
  const fmt = QR_FORMAT_M[mask];
  const bit = i => (fmt >> i) & 1;
  // ISO/IEC 18004 Figure 25: bit 14 (MSB) at (8,0)/(size-1,8), bit 0 (LSB) at (0,8)/(8,size-1).
  for (let i = 0; i <= 5; i++) mod[8][i] = bit(14 - i);
  mod[8][7] = bit(8);
  mod[8][8] = bit(7);
  mod[7][8] = bit(6);
  for (let i = 0; i <= 5; i++) mod[5 - i][8] = bit(5 - i);

  for (let i = 0; i < 7; i++) mod[size - 1 - i][8] = bit(14 - i);
  for (let i = 0; i < 8; i++) mod[8][size - 8 + i] = bit(7 - i);
}

function qrPenalty(size, mod) {
  let score = 0;
  const line = get => {
    let run = 1;
    for (let i = 1; i < size; i++) {
      if (get(i) === get(i - 1)) run++;
      else {
        if (run >= 5) score += 3 + (run - 5);
        run = 1;
      }
    }
    if (run >= 5) score += 3 + (run - 5);
  };
  for (let r = 0; r < size; r++) line(c => mod[r][c]);
  for (let c = 0; c < size; c++) line(r => mod[r][c]);
  for (let r = 0; r < size - 1; r++) {
    for (let c = 0; c < size - 1; c++) {
      const s = mod[r][c] + mod[r][c + 1] + mod[r + 1][c] + mod[r + 1][c + 1];
      if (s === 0 || s === 4) score += 3;
    }
  }
  return score;
}

/** Encode a UTF-8 string into a QR matrix ({ size, modules }), or null if too long. */
function qrMatrix(text) {
  if (typeof text !== 'string') return null;
  const bytes = new TextEncoder().encode(text);
  const version = qrPickVersion(bytes.length);
  if (!version) return null;

  const codewords = qrEncodeCodewords(bytes, version);
  const base = qrBuildBase(version);
  qrPlaceData(base.size, base.mod, base.func, codewords);

  let bestMask = 0;
  let bestScore = Infinity;
  let bestMod = null;
  for (let mask = 0; mask < 8; mask++) {
    const m = base.mod.map(row => row.slice());
    for (let r = 0; r < base.size; r++) {
      for (let c = 0; c < base.size; c++) {
        if (!base.func[r][c] && qrMaskBit(mask, r, c)) m[r][c] ^= 1;
      }
    }
    qrApplyFormat(base.size, m, mask);
    const s = qrPenalty(base.size, m);
    if (s < bestScore) {
      bestScore = s;
      bestMask = mask;
      bestMod = m;
    }
  }
  return { version, size: base.size, mask: bestMask, modules: bestMod };
}

/** Render a UTF-8 string as an inline SVG QR code with a 4-module white quiet zone. */
function qrSvg(text, { label = 'QRコード', quiet = 4 } = {}) {
  const mat = qrMatrix(text);
  if (!mat) return '';
  const total = mat.size + quiet * 2;
  let path = '';
  for (let r = 0; r < mat.size; r++) {
    for (let c = 0; c < mat.size; c++) {
      if (mat.modules[r][c]) path += `M${c + quiet},${r + quiet}h1v1h-1z`;
    }
  }
  const safeLabel = typeof esc === 'function' ? esc(label) : String(label).replace(/[&<>"']/g, ch => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[ch]));
  return `<svg class="qr-svg" viewBox="0 0 ${total} ${total}" role="img" aria-label="${safeLabel}" shape-rendering="crispEdges">`
    + `<rect width="${total}" height="${total}" fill="#fff"/>`
    + `<path d="${path}" fill="#111"/></svg>`;
}
