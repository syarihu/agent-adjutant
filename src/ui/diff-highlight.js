/* ── Shared syntax highlighting for diffs (pure: no DOM, no storage, no network) ─────────────────────────────────────────────────
   Maps a file path to a highlight.js language id and highlights a unified-diff hunk one side at a time (old = context + removed,
   new = context + added), splitting multi-line spans cleanly so every line is self-contained and safe to insert as HTML.
   Loaded after util.js (`esc`). Reused by task-detail.js and (later) pr-diff.js.
   Nothing of a diff reaches the output unescaped: highlight.js HTML is scanned strictly for `<span class="hljs-...">` and `</span>`
   tokens only; any unexpected tag or malformed markup causes a safe fallback (`null`). Control and Unicode BiDi formatting marks are
   converted to visible `⟨U+XXXX⟩` tokens in text nodes before re-escaping. */

const DIFF_HL_MAX_LINES = 1500;
const DIFF_HL_MAX_CHARS = 120000;
const DIFF_HL_MAX_LINE_CHARS = 2000;

const DIFF_HL_LANG_BY_EXT = {
  rs: 'rust',
  js: 'javascript',
  mjs: 'javascript',
  cjs: 'javascript',
  jsx: 'javascript',
  ts: 'typescript',
  mts: 'typescript',
  cts: 'typescript',
  tsx: 'typescript',
  css: 'css',
  html: 'xml',
  htm: 'xml',
  xml: 'xml',
  svg: 'xml',
  xhtml: 'xml',
  json: 'json',
  toml: 'ini',
  ini: 'ini',
  yaml: 'yaml',
  yml: 'yaml',
  md: 'markdown',
  markdown: 'markdown',
  mdx: 'markdown',
  sh: 'bash',
  bash: 'bash',
  zsh: 'bash',
  env: 'bash',
  kt: 'kotlin',
  kts: 'kotlin',
  java: 'java',
  swift: 'swift',
  py: 'python',
  pyi: 'python',
};

const DIFF_HL_LANG_BY_NAME = {
  '.bashrc': 'bash',
  '.zshrc': 'bash',
  '.bash_profile': 'bash',
  '.profile': 'bash',
  '.env': 'bash',
};

/* Replace control characters and Unicode BiDi formatting marks with visible tokens before escaping. */
function visibleDiffText(text) {
  return String(text ?? '').replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, ch => {
    const hex = ch.codePointAt(0).toString(16).toUpperCase().padStart(4, '0');
    return `⟨U+${hex}⟩`;
  });
}

/* Return the highlight.js language id for `path`, or `null` when unknown. No auto-detection. */
function diffHighlightLang(path) {
  const s = String(path ?? '');
  if (!s) return null;
  const slash = Math.max(s.lastIndexOf('/'), s.lastIndexOf('\\'));
  const base = (slash >= 0 ? s.slice(slash + 1) : s).toLowerCase();
  if (!base) return null;
  if (Object.hasOwn(DIFF_HL_LANG_BY_NAME, base)) return DIFF_HL_LANG_BY_NAME[base];
  const dot = base.lastIndexOf('.');
  if (dot <= 0 || dot === base.length - 1) return null;
  const ext = base.slice(dot + 1);
  return Object.hasOwn(DIFF_HL_LANG_BY_EXT, ext) ? DIFF_HL_LANG_BY_EXT[ext] : null;
}

/* Return true when `lines` (strings or `{ text }` objects) fit within the highlighting limits. */
function diffHighlightWithinLimits(lines, opts = {}) {
  const maxLines = opts.maxLines ?? DIFF_HL_MAX_LINES;
  const maxChars = opts.maxChars ?? DIFF_HL_MAX_CHARS;
  const maxLineChars = opts.maxLineChars ?? DIFF_HL_MAX_LINE_CHARS;
  if (!Array.isArray(lines) || lines.length > maxLines) return false;
  let total = 0;
  for (const item of lines) {
    const text = typeof item === 'string' ? item : String(item?.text ?? '');
    const clean = text.endsWith('\r') ? text.slice(0, -1) : text;
    if (clean.length > maxLineChars) return false;
    total += clean.length + 1;
    if (total > maxChars) return false;
  }
  return true;
}

const DH_ENTITY_MAP = {
  '&amp;': '&',
  '&lt;': '<',
  '&gt;': '>',
  '&quot;': '"',
  '&#x27;': "'",
  '&#39;': "'",
};

function dhUnescapeEntities(s) {
  return s.replace(/&(?:amp|lt|gt|quot|#x27|#39);/g, m => DH_ENTITY_MAP[m]);
}

const DH_SPAN_OPEN_RE = /^<span class="((?:hljs|language)-[A-Za-z0-9_-]+(?: [A-Za-z0-9_-]+)*)">$/;

/* Strictly scan highlight.js HTML and split it into self-contained per-line HTML strings.
   Only `<span class="hljs-...">` and `</span>` tags are allowed; any other tag throws.
   Text segments are decoded in one pass, control/BiDi marks are made visible, and then re-escaped. */
function dhSplitHighlightLines(rawHtml) {
  const html = String(rawHtml ?? '');
  const out = [''];
  const stack = [];
  let i = 0;
  while (i < html.length) {
    const lt = html.indexOf('<', i);
    const textEnd = lt < 0 ? html.length : lt;
    if (textEnd > i) {
      const seg = html.slice(i, textEnd);
      const parts = seg.split('\n');
      for (let p = 0; p < parts.length; p++) {
        if (p > 0) {
          if (stack.length) out[out.length - 1] += '</span>'.repeat(stack.length);
          out.push(stack.length ? stack.join('') : '');
        }
        if (parts[p]) {
          out[out.length - 1] += esc(visibleDiffText(dhUnescapeEntities(parts[p])));
        }
      }
    }
    if (lt < 0) break;
    const gt = html.indexOf('>', lt + 1);
    if (gt < 0) throw new Error('unterminated tag in highlight output');
    const tag = html.slice(lt, gt + 1);
    if (tag === '</span>') {
      if (!stack.length) throw new Error('unbalanced </span> in highlight output');
      stack.pop();
      out[out.length - 1] += '</span>';
    } else if (DH_SPAN_OPEN_RE.test(tag)) {
      stack.push(tag);
      out[out.length - 1] += tag;
    } else {
      throw new Error('unexpected tag in highlight output');
    }
    i = gt + 1;
  }
  if (stack.length) out[out.length - 1] += '</span>'.repeat(stack.length);
  return out;
}

/* Highlight one hunk's lines (`[{ kind: 'add'|'del'|'ctx'|'meta', text }]`) for `lang` using `engine` (a highlight.js instance).
   Old side (`ctx` + `del`) and new side (`ctx` + `add`) are highlighted separately so removed lines do not perturb added lines
   and multi-line strings/comments keep their color within the hunk.
   Returns an array of safe per-line HTML strings aligned with `lines` (`null` for `meta` lines), or `null` when skipped or on error. */
function diffHighlightHunk(lines, lang, engine, opts = {}) {
  if (!Array.isArray(lines) || !lines.length || !lang) return null;
  if (!engine || typeof engine.highlight !== 'function' || typeof engine.getLanguage !== 'function') return null;
  try {
    if (!engine.getLanguage(lang)) return null;
  } catch {
    return null;
  }
  const maxLines = opts.maxLines ?? DIFF_HL_MAX_LINES;
  const maxChars = opts.maxChars ?? DIFF_HL_MAX_CHARS;
  const maxLineChars = opts.maxLineChars ?? DIFF_HL_MAX_LINE_CHARS;
  if (lines.length > maxLines) return null;

  const oldIdx = [];
  const oldTexts = [];
  const newIdx = [];
  const newTexts = [];
  let totalChars = 0;

  for (let i = 0; i < lines.length; i++) {
    const l = lines[i];
    if (!l || l.kind === 'meta') continue;
    const raw = String(l.text ?? '');
    const text = raw.endsWith('\r') ? raw.slice(0, -1) : raw;
    if (text.length > maxLineChars) return null;
    totalChars += text.length + 1;
    if (totalChars > maxChars) return null;
    if (l.kind === 'del' || l.kind === 'ctx') {
      oldIdx.push(i);
      oldTexts.push(text);
    }
    if (l.kind === 'add' || l.kind === 'ctx') {
      newIdx.push(i);
      newTexts.push(text);
    }
  }

  if (!oldIdx.length && !newIdx.length) return null;

  const result = new Array(lines.length).fill(null);
  try {
    if (oldIdx.length) {
      const oldHtml = engine.highlight(oldTexts.join('\n'), { language: lang, ignoreIllegals: true }).value;
      const oldLines = dhSplitHighlightLines(oldHtml);
      if (oldLines.length !== oldIdx.length) return null;
      for (let j = 0; j < oldIdx.length; j++) {
        const idx = oldIdx[j];
        if (lines[idx].kind === 'del') result[idx] = oldLines[j];
        else if (!newIdx.length) result[idx] = oldLines[j];
      }
    }
    if (newIdx.length) {
      const newHtml = engine.highlight(newTexts.join('\n'), { language: lang, ignoreIllegals: true }).value;
      const newLines = dhSplitHighlightLines(newHtml);
      if (newLines.length !== newIdx.length) return null;
      for (let j = 0; j < newIdx.length; j++) {
        result[newIdx[j]] = newLines[j];
      }
    }
  } catch {
    return null;
  }
  return result;
}
