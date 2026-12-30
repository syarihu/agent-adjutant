/* Phone-width tap highlight suppression and immediate press feedback (src/ui/motion.css).
   Run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');

const uiDir = path.join(__dirname, '..');
const css = fs.readFileSync(path.join(uiDir, 'motion.css'), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
const assetsRs = fs.readFileSync(path.join(uiDir, '..', 'transport', 'board_http', 'assets.rs'), 'utf8');

function extractMediaBlocks(src, header) {
  const blocks = [];
  let idx = 0;
  while ((idx = src.indexOf(header, idx)) !== -1) {
    const open = src.indexOf('{', idx);
    if (open === -1) break;
    let depth = 0;
    let end = open;
    for (; end < src.length; end++) {
      if (src[end] === '{') depth++;
      else if (src[end] === '}') {
        depth--;
        if (depth === 0) break;
      }
    }
    blocks.push(src.slice(open + 1, end));
    idx = end + 1;
  }
  return blocks;
}

const phoneBlocks = extractMediaBlocks(css, '@media (max-width: 720px) {');
const phoneMotionBlocks = extractMediaBlocks(css, '@media (max-width: 720px) and (prefers-reduced-motion: no-preference)');
const phoneCss = phoneBlocks.join('\n');
const phoneMotionCss = phoneMotionBlocks.join('\n');

test('motion.css is loaded after the stylesheets it overrides for phone press feedback', () => {
  const order = [
    'tokens.css',
    'components.css',
    'shell.css',
    'review.css',
    'question-card.css',
    'todo.css',
    'my-work-row-html.css',
    'work-term-head.css',
    'work-term.css',
    'work-term-view.css',
    'my-work-others-view.css',
    'persona-chat.css',
    'motion.css',
  ];
  let prev = -1;
  for (const name of order) {
    const pos = assetsRs.indexOf(`../../ui/${name}`);
    assert.ok(pos > prev, `${name} should appear after previous sheet in assets.rs`);
    prev = pos;
  }
});

test('phone tap highlight and touch-action are scoped to browsers at <= 720px and preserve focus outlines', () => {
  assert.ok(phoneBlocks.length >= 1, 'expected @media (max-width: 720px) block in motion.css');
  assert.match(phoneCss, /-webkit-tap-highlight-color:\s*transparent;/);
  assert.match(phoneCss, /touch-action:\s*manipulation;/);
  assert.doesNotMatch(phoneCss, /outline\s*:\s*none/i);
  assert.doesNotMatch(phoneCss, /:focus-visible/);
  assert.ok(phoneCss.includes(':root:not([data-shell="app"])'));
  // Controls that own their own touch-action must be excluded from manipulation.
  for (const owned of ['.rail-more-menu', '.rail-more-backdrop', '.emu-canvas', '.list-resize', '.tp-resize', '.board-side-resize', '.col-resize', '.list-col-resize', '.side-resize']) {
    assert.ok(phoneCss.includes(owned), `expected ${owned} to be excluded from touch-action: manipulation`);
  }
});

test('fallback :active rule covers the exact same target list as -webkit-tap-highlight-color: transparent', () => {
  const norm = s => s.replace(/\s+/g, ' ').trim();
  const readParenGroup = (src, prefix) => {
    const idx = src.search(prefix);
    assert.ok(idx !== -1, `expected pattern ${prefix}`);
    const match = src.slice(idx).match(prefix);
    const open = idx + match[0].length - 1;
    let depth = 0;
    let end = open;
    for (; end < src.length; end++) {
      if (src[end] === '(') depth++;
      else if (src[end] === ')') {
        depth--;
        if (depth === 0) break;
      }
    }
    return src.slice(open + 1, end);
  };
  const tapList = readParenGroup(phoneCss, /:root:not\(\[data-shell="app"\]\)\s*:is\(/);
  const fallbackList = readParenGroup(phoneCss, /:root:not\(\[data-shell="app"\]\)\s*body:not\(\.narrow-dragging\):not\(\.narrow-sliding\)\s*:where\(/);
  const sheetSuppressList = readParenGroup(phoneCss, /:root:not\(\[data-shell="app"\]\)\s*\.rail-more-menu:is\(\.is-dragging,\s*\.is-closing\)\s*:where\(/);
  assert.strictEqual(norm(fallbackList), norm(tapList), 'fallback :active target list must match -webkit-tap-highlight-color target list');
  assert.strictEqual(norm(sheetSuppressList), norm(tapList), 'sheet drag/closing fallback suppression must match -webkit-tap-highlight-color target list');
  assert.match(phoneCss, /opacity:\s*var\(--tap-fallback-opacity,\s*\.72\);/);
  assert.match(phoneCss, /--tap-fallback-opacity:\s*1;/);
});

test('press feedback covers major phone controls and skips disabled ones', () => {
  for (const sel of [
    '.rail-btn',
    '.rail-more-item',
    '.todo-row',
    '.todo-row[aria-current="true"]',
    '.board-row',
    '.board-row[aria-current="page"]',
    '.wk-row[aria-current="true"]',
    '.wk-hd-top .btn-m3-text',
    '.wk-hd-acts .wk-more-btn',
    '.wk-hd-back',
    '.wk-mid-back',
    '.tool-btn',
    '.wk-more-item',
    '.wk-req-btn',
    '.pc-send',
    '.pc-jump',
    '.pc-suggest',
    '.pc-tools-btn',
    '.m3-btn-pick',
    '.choice .pick',
  ]) {
    assert.ok(phoneCss.includes(sel), `expected press rule for ${sel}`);
  }
  assert.doesNotMatch(phoneCss, /\.pc-pin-jump,\s*\.pc-open-term/, '.pc-open-term must keep its tonal press rule');
  assert.match(phoneCss, /:not\(:disabled\):not\(\[aria-disabled="true"\]\):active/);
});

test('press feedback suppresses during pane swipes, slides and bottom sheet drags', () => {
  assert.match(phoneCss, /\.rail-more-menu:not\(\.is-dragging\):not\(\.is-closing\)/);
  assert.match(phoneCss, /body:not\(\.narrow-dragging\):not\(\.narrow-sliding\)/);
  assert.match(phoneCss, /body:is\(\.narrow-dragging, \.narrow-sliding\) :is\(#side-list, #app-main\)/);
  assert.match(phoneCss, /\.wk-row\[aria-current="true"\]:not\(\.wk-hubhead \.wk-row\):not\(\.wk-band-row:not\(\.ov-row-wrap\) \.wk-row\)/);
  assert.match(phoneCss, /\.wk-band-row:not\(\.ov-row-wrap\):not\(\.wk-hubhead > \.wk-band-row\):has\(\.wk-row\[aria-current="true"\]\):has\(\.wk-row:active\)/);
  assert.match(phoneCss, /#wk-groups \.wk-kids >/);
  assert.match(phoneCss, /#wk-groups \.wk-hubhead/);
});

test('scale transforms are guarded by prefers-reduced-motion: no-preference and preserve .pc-jump centering', () => {
  assert.ok(phoneMotionBlocks.length >= 1, 'expected no-preference block for press transforms');
  assert.doesNotMatch(phoneCss, /transform:\s*scale\(/, 'non-reduced-motion block must not apply scale transforms');
  assert.match(phoneMotionCss, /transform:\s*scale\(/);
  assert.match(phoneMotionCss, /transform:\s*translateX\(-50%\)\s*scale\(\.96\)/);
  // Hub and kid cards must keep transform: none so tree lines stay attached.
  assert.doesNotMatch(phoneMotionCss, /\.wk-hubhead:has\(\.wk-row:active\)/);
  assert.doesNotMatch(phoneMotionCss, /\.wk-kids\s*>/);
});
