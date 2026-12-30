/* ── The annotated diff of a PR waiting on your review: parsing, grouping, anchoring and markup ─────────────────────────
   Pure, like pr-read.js: the text of `GET /api/others/diff` and the read-through of `GET /api/others/read` go in, plain values
   and strings come out, with no page and no storage, so `src/ui/tests/pr-diff.test.js` runs them under `node --test`. The
   page's half (what is fetched, filled, shown and clicked) is pr-diff-view.js. Loaded after pr-read.js.

   Everything that came from the diff, from the reader or from the person goes through `esc`, and nothing of it is Markdown. The markup of a
   file (`prDiffShellHtml`, `prDiffBodyHtml`) carries no `id`, no time, no comment, and not which files were opened: those are set in place by the
   page, so a redraw of the panel or of 「拡大」 (which compares markup) does not empty the files that were filled. The comments on the lines
   are made here too (`prdCommentItems`), as items the page puts into the drawn files in place. */

/* A file with more rows than this starts closed behind a button, as a file deleted whole does: drawing it is one write to the page. */
const PRD_BIG_ROWS = 1500;
const PRD_CAT_TAB = { logic: '仕様・ロジック', ui: 'UI', doc: 'ドキュメント', test: 'テスト', resource: 'リソース' };

/* ── parsing ── */

/* A path git quoted because of what is in it: `"a\303\251.txt"` is `aé.txt`. */
function prdUnquote(s) {
  if (!(s.length >= 2 && s[0] === '"' && s[s.length - 1] === '"')) return s;
  const cs = [...s.slice(1, -1)];
  const named = { n: 10, t: 9, a: 7, b: 8, f: 12, r: 13, v: 11, '\\': 92, '"': 34 };
  const bytes = [];
  const enc = new TextEncoder();
  for (let i = 0; i < cs.length; i++) {
    if (cs[i] !== '\\' || i + 1 >= cs.length) { bytes.push(...enc.encode(cs[i])); continue; }
    const next = cs[++i];
    if (/[0-7]/.test(next)) {
      let oct = next;
      while (oct.length < 3 && /[0-7]/.test(cs[i + 1] || '')) oct += cs[++i];
      bytes.push(parseInt(oct, 8) & 255);
    } else if (next in named) bytes.push(named[next]);
    else bytes.push(...enc.encode(next));
  }
  return new TextDecoder().decode(Uint8Array.from(bytes));
}
/* The paths of `rename from` / `rename to` have no `a/` or `b/` in front, so a rename to `a/new.js` is that path. */
/* A path of a `---` / `+++` line, or of the `diff --git` line: unquoted, without git's `a/` or `b/` and the tab it adds. */
const prdPathOf = raw => {
  const p = prdUnquote(String(raw).replace(/\t.*$/, '').trim());
  return p === '/dev/null' ? null : p.replace(/^[ab]\//, '');
};
function prdHeaderPaths(rest) {
  const word = '("(?:[^"\\\\]|\\\\.)*"|\\S+)';
  const m = rest.match(new RegExp(`^${word} ${word}$`));
  if (m) return [prdPathOf(m[1]), prdPathOf(m[2])];
  // A path with a space in it: the same path on both sides, else split at the last ` b/`.
  const same = rest.match(/^a\/(.+) b\/\1$/);
  if (same) return [same[1], same[1]];
  const at = rest.lastIndexOf(' b/');
  return at > 0 ? [prdPathOf(rest.slice(0, at)), prdPathOf(rest.slice(at + 1))] : [null, null];
}

const PRD_HUNK_RE = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/;

/* The hunk that starts at `lines[at]`: exactly as many old and new lines as its header says are taken, so a content line that
   looks like `diff --git` or `--- a/x` stays content. Returns where the next line to read is. */
function prdHunk(f, lines, at) {
  const m = lines[at].match(PRD_HUNK_RE);
  let oldN = Number(m[1]);
  let newN = Number(m[3]);
  let oldLeft = m[2] === undefined ? 1 : Number(m[2]);
  let newLeft = m[4] === undefined ? 1 : Number(m[4]);
  const h = f.hunks.length;
  const hunk = { header: lines[at].replace(/\r$/, ''), oldStart: oldN, newStart: newN, lines: [] };
  f.hunks.push(hunk);
  const push = (kind, text, old, nu) => {
    const l = { kind, old, new: nu, text: text.replace(/\r$/, ''), h, k: f.all.length };
    hunk.lines.push(l);
    f.all.push(l);
  };
  let i = at + 1;
  while (i < lines.length) {
    const s = lines[i];
    // `\ No newline at end of file` can follow the last line of a hunk, after the counts ran out.
    if (s.startsWith('\\')) { push('meta', s, null, null); i++; continue; }
    if (oldLeft <= 0 && newLeft <= 0) break;
    const c = s[0];
    if (c === '+') {
      if (newLeft <= 0) break;
      push('add', s.slice(1), null, newN++); newLeft--;
    } else if (c === '-') {
      if (oldLeft <= 0) break;
      push('del', s.slice(1), oldN++, null); oldLeft--;
    } else if (c === ' ' || s === '') {
      // An empty line is a context line whose space an editor took off.
      if (oldLeft <= 0 || newLeft <= 0) break;
      push('ctx', s.slice(1), oldN++, newN++); oldLeft--; newLeft--;
    } else break;
    i++;
  }
  return i;
}

/* The files of a unified diff, in the order it has them:
   `{ path, oldPath, status: added|deleted|renamed|modified|binary, add, del, hunks: [{ header, oldStart, newStart, lines }], all }`.
   A line is `{ kind: add|del|ctx|meta, old, new, text, h (its hunk), k (its place among all the file's lines) }`. */
function prParseDiff(text) {
  const src = String(text ?? '');
  if (!src) return [];
  const lines = src.split('\n');
  if (lines[lines.length - 1] === '') lines.pop();
  const files = [];
  let f = null;
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (line.startsWith('diff --git ')) {
      const [a, b] = prdHeaderPaths(line.slice('diff --git '.length).replace(/\r$/, ''));
      f = { path: b ?? a ?? '', oldPath: a, status: 'modified', add: 0, del: 0, hunks: [], all: [], via: { header: true } };
      files.push(f);
      i++;
    } else if (!f) i++;
    else if (line.startsWith('@@') && PRD_HUNK_RE.test(line)) i = prdHunk(f, lines, i);
    else {
      // The header lines of a file; after the last hunk anything else (a mail signature) is not part of the diff.
      if (!f.hunks.length) {
        if (line.startsWith('new file mode')) f.status = 'added';
        else if (line.startsWith('deleted file mode')) f.status = 'deleted';
        else if (line.startsWith('rename from ')) { f.rename = true; f.renameFrom = prdUnquote(line.slice(12).replace(/\r$/, '')); }
        else if (line.startsWith('rename to ')) f.renameTo = prdUnquote(line.slice(10).replace(/\r$/, ''));
        else if (line.startsWith('--- ')) f.minus = prdPathOf(line.slice(4));
        else if (line.startsWith('+++ ')) f.plus = prdPathOf(line.slice(4));
        else if (/^Binary files .* differ$/.test(line) || line.startsWith('GIT binary patch')) f.binary = true;
      }
      i++;
    }
  }
  for (const x of files) {
    // `+++`, else `---` (a deleted file), else the rename, else the `diff --git` line (a binary file has no other).
    const named = x.plus ?? x.minus ?? x.renameTo;
    if (named) x.path = named;
    if (x.rename) { x.oldPath = x.renameFrom ?? x.oldPath; x.status = 'renamed'; }
    if (x.binary) x.status = 'binary';
    for (const l of x.all) { if (l.kind === 'add') x.add++; else if (l.kind === 'del') x.del++; }
    delete x.via; delete x.minus; delete x.plus; delete x.rename; delete x.renameFrom; delete x.renameTo; delete x.binary;
  }
  return files;
}

/* ── the category of a path ── */

const prdParts = path => {
  const parts = String(path || '').split('/').filter(Boolean);
  const base = parts.pop() || '';
  return { dirs: parts.map(s => s.toLowerCase()), base, lower: base.toLowerCase(), ext: (base.includes('.') ? base.split('.').pop() : '').toLowerCase() };
};
const PRD_LOCKS = ['cargo.lock', 'package-lock.json', 'yarn.lock', 'pnpm-lock.yaml', 'gemfile.lock', 'poetry.lock', 'composer.lock', 'go.sum'];

/* Lock files, snapshots, minified and generated files, vendored code: what nobody reads by hand. (A later issue's "not counted"
   rule is this one.) commands/adj-reviewer.md ("Split proposal") repeats these lists for the reader: keep them in step. */
function prDiffIsGenerated(path) {
  const { dirs, lower } = prdParts(path);
  if (PRD_LOCKS.includes(lower) || lower.endsWith('.lock')) return true;
  if (/\.(snap|map|min\.js|min\.css|pb\.go|g\.dart)$/.test(lower) || /_pb2\.py$/.test(lower) || /\.generated\./.test(lower)) return true;
  return dirs.some(d => ['__snapshots__', 'vendor', 'node_modules', 'dist'].includes(d));
}

/* One of logic, ui, doc, test, resource, from the path alone. The first rule that matches wins, in this order: generated, test,
   doc, media, ui, build and CI, data and config, else logic. A suffix such as `FooTest.kt` is matched with its capital T, so
   `latest.kt` is not a test. */
function prDiffCategory(path) {
  const { dirs, base, lower, ext } = prdParts(path);
  const inDir = (...names) => dirs.some(d => names.includes(d));
  const full = [...dirs, lower].join('/');
  if (prDiffIsGenerated(path)) return 'resource';
  if (inDir('test', 'tests', '__tests__', 'spec', 'specs', 'testdata', 'fixtures', 'androidtest', 'testfixtures', 'e2e')
    || /\.(test|spec)\./.test(lower) || /_test\./.test(lower) || /^test_.*\.py$/.test(lower) || /_spec\.rb$/.test(lower)
    || /[A-Za-z0-9](Test|Tests)\.(kt|java|swift|scala|groovy|cs)$/.test(base) || /[A-Za-z0-9]Tests\.[^.]+$/.test(base)
    || lower === 'conftest.py' || lower === 'tests.rs' || /_tests\.rs$/.test(lower)) return 'test';
  if (['md', 'mdx', 'markdown', 'rst', 'adoc', 'txt'].includes(ext) || inDir('docs', 'doc', 'documentation')
    || /^(readme|changelog|license|contributing)/.test(lower) || lower === 'authors' || lower === 'notice') return 'doc';
  if (['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'ico', 'bmp', 'ttf', 'otf', 'woff', 'woff2', 'mp3', 'mp4', 'wav', 'pdf'].includes(ext)
    || /(^|\/)res\/(drawable|mipmap|raw|font)[^/]*\//.test(full)) return 'resource';
  if (['css', 'scss', 'sass', 'less', 'styl', 'html', 'htm', 'vue', 'svelte', 'jsx', 'tsx', 'xib', 'storyboard', 'ejs', 'hbs', 'erb', 'njk', 'twig'].includes(ext)
    || inDir('ui', 'components', 'views', 'screens', 'pages', 'layouts', 'templates', 'widgets') || /(^|\/)res\/layout[^/]*\//.test(full)
    || /(View|ViewController)\.swift$/.test(base) || /(Screen|Activity|Fragment)\.kt$/.test(base)) return 'ui';
  if (['cargo.toml', 'package.json', 'build.gradle', 'build.gradle.kts', 'pom.xml', 'go.mod', 'pyproject.toml', 'setup.py', 'gemfile', 'makefile', 'dockerfile'].includes(lower)
    || /^settings\.gradle/.test(lower) || ext === 'mk' || inDir('.github')) return 'logic';
  if (['json', 'yaml', 'yml', 'toml', 'ini', 'xml', 'properties', 'csv', 'strings', 'po', 'arb'].includes(ext)
    || /(^|\/)res\/values[^/]*\//.test(full) || inDir('assets', 'resources', 'i18n', 'locales', 'l10n')) return 'resource';
  return 'logic';
}

/* ── the layout: files in reading order ── */

/* `{ files: [{ i, path, file, cat, add, del, rows, whole, closed, deleted, skippable, note }], missing, rows }`.
   The files are in the reader's reading order (those of `read.order` that the diff has), then the others in the diff's own order. `cat` is the
   chip of the file's kind; `skippable` and `note` are what the reader said of the file in `read.order` (false and '' when it said nothing). `whole` is
   a file deleted whole (by the diff's own word: the record is of the PR's head now, the diff of the read's), `deleted` what the reader said of it (`read.deleted`), `closed`
   that it starts closed (deleted whole, or more than `PRD_BIG_ROWS` rows). `missing` counts the files of `rec.files` that the diff does not have. */
function prDiffLayout(files, read, rec) {
  const byPath = new Map(files.map(f => [f.path, f]));
  const seen = new Set();
  const ordered = [];
  for (const o of read?.order || []) {
    if (byPath.has(o.path) && !seen.has(o.path)) { seen.add(o.path); ordered.push(byPath.get(o.path)); }
  }
  for (const f of files) if (!seen.has(f.path)) { seen.add(f.path); ordered.push(f); }
  const deletedBy = new Map((read?.deleted || []).map(d => [d.path, d]));
  const orderBy = new Map();
  for (const o of read?.order || []) if (!orderBy.has(o.path)) orderBy.set(o.path, o);
  const entries = ordered.map((f, i) => ({
    i, path: f.path, file: f, cat: prDiffCategory(f.path), add: f.add, del: f.del, rows: f.all.length + f.hunks.length,
    whole: f.status === 'deleted', deleted: deletedBy.get(f.path) || null,
    skippable: !!orderBy.get(f.path)?.skippable, note: String(orderBy.get(f.path)?.note ?? ''),
  }));
  entries.forEach(e => { e.closed = e.whole || e.rows > PRD_BIG_ROWS; });
  const missing = (rec?.files || []).filter(x => !byPath.has(x.path)).length;
  return { files: entries, missing, rows: entries.reduce((n, e) => n + e.rows, 0) };
}

/* ── anchoring the reader's annotations ── */

/* The line an annotation is about: `{ hunk, line }` (`line` is the line's place among the file's, `k`), or null. The anchor is a
   substring of one diff line. It is looked for in the text of the lines first; failing that with the marker (`+`, `-`, space)
   in front, and failing that with whitespace made alike. `nth` (default 1) picks among the lines the first pass that found any
   matched; more than there are is null. */
function prDiffAnchor(file, ann) {
  const anchor = String(ann?.anchor ?? '');
  if (!anchor) return null;
  const nth = Math.max(1, Number(ann.nth) || 1);
  const norm = s => s.replace(/\s+/g, ' ').trim();
  const marker = l => (l.kind === 'add' ? '+' : l.kind === 'del' ? '-' : ' ');
  const passes = [
    l => l.text.includes(anchor),
    l => (marker(l) + l.text).includes(anchor),
    norm(anchor) ? l => norm(l.text).includes(norm(anchor)) : null,
  ].filter(Boolean);
  for (const hit of passes) {
    const found = file.all.filter(l => l.kind !== 'meta' && hit(l));
    if (found.length) return found[nth - 1] ? { hunk: found[nth - 1].h, line: found[nth - 1].k } : null;
  }
  return null;
}

/* How a file's comments start, by its extension. An unknown one takes every family. */
function prdCommentFamilies(path) {
  const { lower, ext } = prdParts(path);
  const c = ['rs', 'js', 'mjs', 'cjs', 'ts', 'jsx', 'tsx', 'java', 'kt', 'kts', 'swift', 'go', 'c', 'h', 'cpp', 'hpp', 'cc', 'cs', 'scala', 'dart', 'php', 'css', 'scss', 'groovy', 'gradle'];
  const hash = ['py', 'rb', 'sh', 'bash', 'zsh', 'yaml', 'yml', 'toml', 'mk', 'r', 'pl', 'nix', 'ex', 'exs', 'tf'];
  if (c.includes(ext)) return ['c'];
  if (hash.includes(ext) || lower === 'makefile' || lower === 'dockerfile') return ['hash'];
  if (['sql', 'lua', 'hs'].includes(ext)) return ['dash'];
  if (['html', 'htm', 'xml', 'vue', 'svelte', 'md', 'mdx'].includes(ext)) return ['markup'];
  return ['c', 'hash', 'dash', 'markup'];
}
const PRD_COMMENT_START = {
  c: t => t.startsWith('//') || t.startsWith('/*') || t === '*' || t.startsWith('* ') || t.startsWith('*/'),
  hash: t => t.startsWith('#') && !/^#(!|\[|include\b)/.test(t),
  dash: t => t === '--' || t.startsWith('-- '),
  markup: t => t.startsWith('<!--') || t.startsWith('-->'),
};
const PRD_BLOCKS = { c: ['/*', '*/'], markup: ['<!--', '-->'] };

/* The lines of the comment block that line `k` belongs to, and the one the annotation goes under (`last`): `{ ks, last }`.
   A line that is not a comment is a block of itself. The block runs up and down over lines of the same side (a right-side line
   skips removed lines, a left-side one skips added lines), within the hunk, and stops at the first that is not a comment. A line
   between the opener and the closer of a C block comment or an HTML comment (at most 200 lines of its side apart) is in the block
   from one to the other. */
function prDiffCommentBlock(file, k, path = file.path) {
  const all = file.all;
  const at = all[k];
  if (!at || at.kind === 'meta') return { ks: [k], last: k };
  const side = at.kind === 'del' ? 'left' : 'right';
  const same = l => (side === 'left' ? l.kind === 'del' : l.kind === 'add' || l.kind === 'ctx');
  const families = prdCommentFamilies(path);
  const inHunk = i => i >= 0 && i < all.length && all[i].h === at.h;
  const sameSide = (from, step) => {
    const out = [];
    for (let i = from; inHunk(i); i += step) if (same(all[i])) out.push(i);
    return out;
  };
  for (const fam of families.filter(f => PRD_BLOCKS[f])) {
    const [open, close] = PRD_BLOCKS[fam];
    const up = sameSide(k, -1).slice(0, 200);
    const o = (() => {
      for (const i of up) {
        const t = all[i].text;
        if (i < k && t.includes(close)) return -1;
        if (t.includes(open) && (!t.includes(close) || t.lastIndexOf(open) > t.lastIndexOf(close))) return i;
      }
      return -1;
    })();
    if (o < 0) continue;
    const c = sameSide(k, 1).slice(0, 200).find(i => i > o && all[i].text.includes(close));
    if (c === undefined) continue;
    const ks = sameSide(o, 1).filter(i => i <= c);
    return { ks, last: c };
  }
  const isComment = i => {
    const t = all[i].text.trim();
    return families.some(f => PRD_COMMENT_START[f](t));
  };
  if (!isComment(k)) return { ks: [k], last: k };
  const ks = [k];
  for (const i of sameSide(k - 1, -1)) { if (!isComment(i)) break; ks.unshift(i); }
  for (const i of sameSide(k + 1, 1)) { if (!isComment(i)) break; ks.push(i); }
  return { ks, last: ks[ks.length - 1] };
}

/* Where each annotation goes: `{ files: Map(path -> { byLine: Map(k -> [annotation index]), tint: Set(k), unanchored: [index], at: Map(index -> 'right:42'), since: Map(k -> [comment index]), count }), orphans: [index] }`.
   A `tr` goes under the last line of its comment block and tints the block; an `ex` or a `concern` goes under its line and tints it. An
   annotation whose anchor is not found is `unanchored` in its file; one whose path is not in the diff is an orphan. The comments of
   `read.sinceReview.comments` that name a file of the diff and a line found in it are placed under that line (`since`, by index into
   those comments); they are not counted in `count`, and the ones not found are not drawn on lines. */
function prDiffResolve(files, read) {
  const out = new Map(files.map(f => [f.path, { byLine: new Map(), tint: new Set(), unanchored: [], at: new Map(), since: new Map(), count: 0 }]));
  const orphans = [];
  (read?.annotations || []).forEach((ann, idx) => {
    const file = files.find(f => f.path === ann.path);
    if (!file) { orphans.push(idx); return; }
    const r = out.get(file.path);
    r.count++;
    const found = prDiffAnchor(file, ann);
    if (!found) { r.unanchored.push(idx); return; }
    const block = ann.kind === 'tr' ? prDiffCommentBlock(file, found.line) : { ks: [found.line], last: found.line };
    block.ks.forEach(k => r.tint.add(k));
    if (!r.byLine.has(block.last)) r.byLine.set(block.last, []);
    r.byLine.get(block.last).push(idx);
    const l = file.all[found.line];
    r.at.set(idx, `${prDiffSideOf(l)}:${prDiffShownNo(l)}`);
  });
  (read?.sinceReview?.comments || []).forEach((c, i) => {
    const file = c?.path ? files.find(f => f.path === c.path) : null;
    if (!file) return;
    const k = prDiffFindLine(file, c.line);
    if (k == null) return;
    const since = out.get(file.path).since;
    if (!since.has(k)) since.set(k, []);
    since.get(k).push(i);
  });
  return { files: out, orphans };
}

/* ── lines and drafts ── */

/* GitHub's numbering: a removed line is on the left at its old number, every other line on the right at its new one. */
function prDiffSideOf(l) { return l?.kind === 'del' ? 'left' : 'right'; }
/* The one number column: the new number, and for a removed line the old one. */
function prDiffShownNo(l) { return l?.kind === 'del' ? l.old : l?.kind === 'meta' ? null : l?.new ?? null; }
/* The place (`k`) of the line a point's `line` names: the added or context line with that new number, else the removed line
   with that old number, else null (the file's top). */
function prDiffFindLine(file, line) {
  const n = Number(line);
  if (!n) return null;
  const hit = file.all.find(l => (l.kind === 'add' || l.kind === 'ctx') && l.new === n) || file.all.find(l => l.kind === 'del' && l.old === n);
  return hit ? hit.k : null;
}
/* The place (`k`) of the line numbered `line` on `side`, as GitHub numbers them: on the right the added or context line with that new
   number, on the left the removed line with that old number. Null when the file has none. (`prDiffFindLine` does not know the side.) */
const PRD_AT_CACHE = new WeakMap();
function prDiffFindAt(file, side, line) {
  const n = Number(line);
  if (!file || !n) return null;
  let at = PRD_AT_CACHE.get(file);
  if (!at) {
    at = new Map();
    for (const l of file.all) {
      if (l.kind === 'del') { if (!at.has(`left:${l.old}`)) at.set(`left:${l.old}`, l.k); }
      else if ((l.kind === 'add' || l.kind === 'ctx') && !at.has(`right:${l.new}`)) at.set(`right:${l.new}`, l.k);
    }
    PRD_AT_CACHE.set(file, at);
  }
  return at.get(`${side === 'left' ? 'left' : 'right'}:${n}`) ?? null;
}
/* Where the comment `d` (a draft, or an open editor, which has the same `path`, `side` and `line`) goes among the layout's files `entries`:
   `{ entry, k, lost }`, `k` being the place of its line, or null when it is a comment on the file (no `line`) or its line is not in the file's
   diff (`lost`). Null when it has no `path` or the diff has no such file. */
function prDiffPlaceOf(entries, d) {
  if (!d?.path) return null;
  const entry = (entries || []).find(x => x.path === d.path);
  if (!entry) return null;
  if (!d.line) return { entry, k: null, lost: false };
  const k = prDiffFindAt(entry.file, d.side, d.line);
  return { entry, k, lost: k == null };
}
/* The drafts the diff cannot show: `{ whole, off }`, the ones with no `path` and the ones with a path the diff does not have. `entries` is
   the layout's files, null when there is no diff to show (every draft with a path is off), undefined while it is still on its way (only the
   ones with no path are listed, since the rest are not known to be off). */
function prDiffUnplaced(entries, drafts) {
  const whole = [];
  const off = [];
  for (const d of drafts || []) {
    if (!d.path) whole.push(d);
    else if (entries !== undefined && !prDiffPlaceOf(entries, d)) off.push(d);
  }
  return { whole, off };
}
/* A draft of the person's own, from a line of the diff (or a file, with no `line`), as a comment: `source` 'reader' when it is a concern's
   draft the person made theirs, and `sha` the head of the read-through whose diff was on screen. */
function prDiffDraft(doc, { path, line = null, side = 'right', body = '', source = 'person', sha = null }) {
  const d = { key: prNextKey(doc, 'p'), source: source === 'reader' ? 'reader' : 'person', path };
  if (line) d.line = line;
  d.side = side === 'left' ? 'left' : 'right';
  d.body = body;
  if (sha) d.sha = sha;
  return d;
}
/* "right:42" (or "3:right:42", with the file's place in front) as `{ side, line }`, or null. */
function prDiffAtOf(text) {
  const m = String(text || '').match(/^(?:\d+:)?(right|left):(\d+)$/);
  return m ? { side: m[1], line: Number(m[2]) } : null;
}

/* ── markup ── */

/* What stands over the files: only that files of the record are missing from the diff, said once; nothing when none are. */
function prDiffBarHtml(layout) {
  return layout.missing ? `<div class="tp-muted prd-missing" role="note">${esc(`差分にないファイル ${layout.missing} 件（GitHub で見てください）`)}</div>` : '';
}

const prdFileName = e => (e.file.status === 'renamed' && e.file.oldPath ? `${e.file.oldPath} → ${e.path}` : e.path);
const prdStat = e => `<span class="prd-stat"><span class="add">+${e.add}</span> <span class="del">−${e.del}</span></span>`;

/* A file's header and an empty body to be filled later (`--prd-rows` holds its height). The header has the file's kind and, when the
   reader said so, 飛ばしてよい; under it an empty slot for the comments on the file (`data-prd-fcmts`, filled in place), and the reader's note
   on the file. A file deleted whole, or a very long one,
   starts closed behind a button (a deleted one with what the reader said of it). */
function prDiffShellHtml(e, res) {
  const n = res?.count || 0;
  const why = e.whole
    ? (e.deleted ? (e.deleted.reason ? `理由: ${esc(e.deleted.reason)}` : `作者への質問: ${esc(e.deleted.question)}`) : '丸ごと削除されたファイルです')
    : `${e.rows} 行あるため閉じています`;
  const gone = e.closed
    ? `<div class="prd-gone">${why} <button type="button" class="btn-m3-text prd-open" data-prd-open="${e.i}">${e.whole ? `−${e.del} 行を表示` : `${e.rows} 行を表示`}</button></div>` : '';
  return `<section class="m3-filled-card pr-sec prd-file" data-prd-file="${e.i}" data-prd-cat="${e.cat}">`
    + `<header class="prd-file-head"><code class="pr-loc prd-path">${esc(prdFileName(e))}</code><span class="pr-chip">${esc(PRD_CAT_TAB[e.cat])}</span>${e.skippable ? '<span class="pr-chip pr-skippable">飛ばしてよい</span>' : ''}${prdStat(e)}${n ? `<span class="tp-muted">注釈 ${n}</span>` : ''}</header>`
    + `<div class="prd-fcmts" data-prd-fcmts></div>${String(e.note ?? '').trim() ? `<div class="prd-file-note">${esc(e.note)}</div>` : ''}${gone}<div class="prd-body" data-prd-body="${e.i}"${e.closed ? ' hidden' : ''} style="--prd-rows:${e.rows}"></div></section>`;
}

const PRD_ANN_LABEL = { tr: '訳', ex: '解説', concern: '気になる' };
/* One annotation under its line: 訳 (a translated comment), 解説 (what the line does) or 気になる (what deserves a question); a kind
   not known is drawn as 解説. The text is shown whole. 解説 has 「コメント」, which opens an empty comment on the line as its 「＋」 does, and 気になる
   has 「コメントにする」, which opens one filled with the reader's draft; both have 「聞く」, unless `opts.plain` leaves out the buttons, for a place
   that only reads (the question card's evidence); the default is the diff's own. */
function prdAnnHtml(idx, ann, at, readerOpen = true, opts = {}) {
  const kind = ann.kind === 'tr' || ann.kind === 'concern' ? ann.kind : 'ex';
  const acts = kind !== 'tr' && !opts.plain
    ? `<div class="prd-ann-acts"><button type="button" class="btn-m3-text pr-act" data-prd-todraft="${idx}"${at ? ` data-prd-at="${esc(at)}"` : ''}${kind === 'concern' ? ' title="AI の文を、この行のコメントにします"' : ''}>${kind === 'concern' ? 'コメントにする' : 'コメント'}</button><button type="button" class="btn-m3-text pr-act" data-prd-ask="${idx}"${at ? ` data-prd-at="${esc(at)}"` : ''}${readerOpen ? '' : ` disabled title="${esc(PR_ASK_OFF_WHY)}"`}>聞く</button></div>` : '';
  return `<div class="prd-ann prd-ann-${kind}" data-prd-ann="${idx}"><span class="prd-ann-k">${PRD_ANN_LABEL[kind]}</span><div class="prd-ann-text">${esc(ann.text)}</div>${acts}</div>`;
}

/* One comment of your last review under its line, with how it was dealt with since. */
function prdPrevHtml(c) {
  const status = String(c?.status ?? '');
  return `<div class="prd-ann prd-ann-prev"><span class="prd-ann-k">前回のあなたのコメント <span class="pr-chip pr-since-${esc(status)}">${esc(PR_SINCE_STATUS[status] || status)}</span></span><div class="prd-ann-text">${esc(c?.note)}</div></div>`;
}

const prdPlainText = text => esc(typeof visibleDiffText === 'function' ? visibleDiffText(text) : text);

/* Highlight the given hunk indices of `file` using the shared diff highlighter.
   Each hunk is passed whole so multi-line strings/comments stay colored accurately in excerpts.
   Returns a Map of line index `k` -> safe HTML string, or null when skipped or unavailable. */
function prdHighlightHunks(file, hunkIndices, engine) {
  if (!engine || !file || typeof diffHighlightLang !== 'function' || typeof diffHighlightHunk !== 'function' || typeof diffHighlightWithinLimits !== 'function') return null;
  const lang = diffHighlightLang(file.path);
  if (!lang) return null;
  const hunks = file.hunks || [];
  const byLine = new Map();
  for (const hIdx of hunkIndices) {
    const h = hunks[hIdx];
    if (!h?.lines?.length || !diffHighlightWithinLimits(h.lines)) continue;
    const res = diffHighlightHunk(h.lines, lang, engine);
    if (!res) continue;
    for (let j = 0; j < h.lines.length; j++) {
      const l = h.lines[j];
      if (res[j] != null && l.kind !== 'meta') byLine.set(l.k, res[j]);
    }
  }
  return byLine.size ? byLine : null;
}

/* Whether `file` is eligible for syntax highlighting under the shared language and size limits. */
function prdCanHighlightFile(file) {
  if (!file || file.status === 'binary' || !file.hunks?.length) return false;
  if (typeof diffHighlightLang !== 'function' || typeof diffHighlightWithinLimits !== 'function') return false;
  return !!diffHighlightLang(file.path) && diffHighlightWithinLimits(file.all);
}

/* Highlight all hunks of `file` when it is eligible under the shared limits. */
function prdHighlightFile(file, engine) {
  if (!engine || !prdCanHighlightFile(file)) return null;
  return prdHighlightHunks(file, file.hunks.map((_, i) => i), engine);
}

/* A file's hunks, every line of them, with the annotations, then the comments of your last review, under their lines. `readerOpen` false turns the annotations' 「聞く」 off.
   `opts.hljs` supplies a loaded highlight.js engine for syntax highlighting; plain escaped text is used otherwise or when limits are exceeded. */
function prDiffBodyHtml(e, res, read, readerOpen = true, opts = {}) {
  const anns = read?.annotations || [];
  const prevs = read?.sinceReview?.comments || [];
  const f = e.file;
  const lost = (res?.unanchored || []).map(idx => `<div class="prd-ann prd-ann-lost"><span class="prd-ann-k">行が見つからない注釈</span> <code>${esc(anns[idx].anchor)}</code>`
    + `<div class="prd-ann-text">${esc(anns[idx].text)}</div></div>`).join('');
  if (f.status === 'binary') return `${lost}<div class="tp-muted prd-note">バイナリファイルです</div>`;
  if (!f.hunks.length) return `${lost}<div class="tp-muted prd-note">内容の変更はありません</div>`;
  const hl = opts?.hlMap !== undefined ? opts.hlMap : (opts?.hljs ? prdHighlightFile(f, opts.hljs) : null);
  const cls = { add: 'prd-a', del: 'prd-d', ctx: 'prd-c' };
  const rows = f.hunks.map(h => `<div class="prd-h">${esc(h.header)}</div>` + h.lines.map(l => {
    if (l.kind === 'meta') return `<div class="prd-l prd-m"><span class="prd-no"></span><span class="prd-sign"></span><span class="prd-code">${prdPlainText(l.text)}</span></div>`;
    const no = prDiffShownNo(l);
    const side = prDiffSideOf(l);
    const label = `${e.path}:${no}${side === 'left' ? '（削除された側）' : ''} にコメント`;
    const hlLine = hl?.get(l.k);
    const code = hlLine != null ? hlLine : prdPlainText(l.text);
    const line = `<div class="prd-l ${cls[l.kind]}${res?.tint.has(l.k) ? ' prd-tint' : ''}${hlLine != null ? ' is-hl' : ''}" data-prd-i="${l.k}"><span class="prd-no">${no}</span>`
      + `<span class="prd-sign">${l.kind === 'add' ? '+' : l.kind === 'del' ? '-' : ' '}</span><span class="prd-code">${code}</span>`
      + `<button type="button" class="prd-plus" data-prd-plus="${e.i}:${side}:${no}" aria-label="${esc(label)}" title="この行にコメント">＋</button></div>`;
    return line + (res?.byLine.get(l.k) || []).map(idx => prdAnnHtml(idx, anns[idx], res.at.get(idx), readerOpen)).join('')
      + (res?.since?.get(l.k) || []).map(i => prdPrevHtml(prevs[i])).join('');
  }).join('')).join('');
  return `${lost}${rows}`;
}

/* The label of each path in 「拡大」's index: the shortest suffix of its path that no other file of the diff shares (the file name
   unless two files have it), with the whole path as the title. */
function prDiffLabels(paths) {
  const segs = paths.map(p => String(p).split('/').filter(Boolean));
  // How many paths have each suffix, by its length: a path is told apart at the first length no other path shares.
  const count = new Map();
  segs.forEach(s => { for (let n = 1; n <= s.length; n++) { const k = `${n}\0${s.slice(-n).join('/')}`; count.set(k, (count.get(k) || 0) + 1); } });
  return new Map(paths.map((p, idx) => {
    const s = segs[idx];
    const suffix = n => s.slice(-n).join('/');
    let n = 1;
    while (n < s.length && count.get(`${n}\0${suffix(n)}`) > 1) n++;
    return [p, { label: suffix(n) || p, title: p }];
  }));
}

/* ── comments on the lines ── */

/* The key of an open editor for a new comment: one per line (or per file, with no line). */
const prdBoxKey = ({ path, side, line }) => `new:${path}|${side === 'left' ? 'left' : 'right'}|${line ?? ''}`;
const prdHash = text => {
  let h = 5381;
  for (let i = 0; i < text.length; i++) h = ((h << 5) + h + text.charCodeAt(i)) | 0;
  return `${(h >>> 0).toString(36)}-${text.length.toString(36)}`;
};
const PRD_STALE_TITLE = '下読みし直す前の差分の行です。行がずれていないか確かめてください';
const PRD_SENT_DELETE_TITLE = 'adj の一覧から消します（GitHub の pending review や worker への指示は消えません）';

/* One comment as an element: saved (text, with 編集 and 削除), or an editor (`o.box` is `{ text }`: 保存 for a saved one being edited, コメントを足す for a
   new one, which `d.key` is not one of). A comment already sent (`sentAt`) is read-only, with 削除 only. `o`: `readSha` (the head of the read-through on
   screen: a comment written on another head says so), `to` ('worker': a task's own read-through, where sent is 渡しました), `lost` (its line is
   not in the file's diff), `failedWhy` (why the last push left it out). Buttons and boxes are not disabled here: the page does that in place
   (`locked`), since it changes without the markup. */
function prdCommentHtml(d, o = {}) {
  const sent = !!d.sentAt;
  const box = o.box || null;
  const isNew = !!box && !!box.isNew;
  const state = sent ? (o.to === 'worker' ? '渡しました' : '積みました') : '未送信';
  const chips = `<span class="pr-chip ${sent ? 'pr-chip-sent' : 'prd-chip-unsent'}">${state}</span>`
    + (d.source === 'reader' ? '<span class="pr-chip" title="AI 下読みの文を元にしたコメントです">AI の文から</span>' : '')
    + (d.sha && o.readSha && d.sha !== o.readSha ? `<span class="pr-chip prd-chip-warn" title="${esc(PRD_STALE_TITLE)}">${esc(`${prSha7(d.sha)} の差分で書きました`)}</span>` : '')
    + (o.lost ? `<span class="prd-cmt-lost">${esc(`行が見つからないコメント（${prDraftLocation(d)}）`)}</span>` : '');
  const btn = (act, label, cls, extra = '') => `<button type="button" class="${cls} pr-act" data-prd-cmt-act="${act}"${extra}>${label}</button>`;
  const key = isNew ? prdBoxKey(d) : d.key;
  let kind;
  let acts;
  let body;
  if (box) {
    kind = isNew ? 'new' : 'edit';
    const text = String(box.text ?? '');
    acts = `<div class="prd-cmt-acts">${btn('cancel', 'やめる', 'btn-m3-text')}${isNew ? btn('add', 'コメントを足す', 'btn-m3-primary', text.trim() ? '' : ' disabled') : btn('save', '保存', 'btn-m3-primary', text.trim() ? '' : ' disabled')}</div>`;
    body = `<textarea class="prd-cmt-body" data-prd-box="${esc(key)}" aria-label="${esc(`${prDraftLocation(d)} へのコメント`)}" placeholder="コメントを書く" spellcheck="false">\n${esc(text)}</textarea>`;
  } else {
    kind = sent ? 'sent' : 'saved';
    acts = `<span class="prd-cmt-btns">${sent ? '' : btn('edit', '編集', 'btn-m3-text')}${btn('delete', '削除', 'btn-m3-text', sent ? ` title="${esc(PRD_SENT_DELETE_TITLE)}"` : '')}</span>`;
    body = `<div class="prd-cmt-text">${esc(d.body)}</div>`;
  }
  const why = !box && !sent && o.failedWhy ? `<div class="pr-why" role="note">積めませんでした: ${esc(o.failedWhy)}</div>` : '';
  return `<div class="prd-cmt prd-cmt-${kind}" data-prd-cmt="${esc(key)}"><div class="prd-cmt-head"><span class="prd-cmt-who">あなた</span>${chips}${box ? '' : acts}</div>${body}${box ? acts : ''}${why}</div>`;
}

/* The comments to put on a diff, from the document's drafts and the editors that are open: `[{ key, kind, i, k, lost, html, sig }]` in the order
   to draw them (the drafts as the document has them, then the open editors), each with the file it is in (`i`, the layout's index of it), and
   `k` the place of its line (null: in the file's slot). A comment that cannot be placed is not here (`prDiffUnplaced`). `boxes` maps a key to
   what is being typed: `{ text, ... }` of a saved comment's editor (`kind` 'edit'), or `{ kind: 'new', path, side, line, source, text }` of a
   new one (`prdBoxKey`'s key). `sig` changes when what the element says changes, not with the text being typed in it, which the page keeps. `o`:
   `readSha`, `to` and `failed` (a Map of key -> why the last push left a draft out). */
function prdCommentItems(entries, doc, boxes, o = {}) {
  const items = [];
  for (const d of doc?.drafts || []) {
    const place = prDiffPlaceOf(entries, d);
    if (!place) continue;
    const typed = boxes?.get(d.key);
    // What is in the pending review is not edited here.
    const box = typed && typed.kind === 'edit' && !d.sentAt ? { text: typed.text } : null;
    const opts = { readSha: o.readSha, to: o.to, lost: place.lost, failedWhy: o.failed?.get(d.key) || '', box };
    const bare = prdCommentHtml(d, { ...opts, box: box && { text: '' } });
    items.push({ key: d.key, kind: box ? 'edit' : d.sentAt ? 'sent' : 'saved', i: place.entry.i, k: place.k, lost: place.lost, html: prdCommentHtml(d, opts), sig: prdHash(bare) });
  }
  for (const [key, typed] of boxes || []) {
    if (typed.kind !== 'new') continue;
    const place = prDiffPlaceOf(entries, typed);
    if (!place) continue;
    const d = { path: typed.path, line: typed.line || undefined, side: typed.side, source: typed.source, body: '' };
    const opts = { readSha: o.readSha, to: o.to, lost: place.lost, box: { isNew: true, text: typed.text } };
    const bare = prdCommentHtml(d, { ...opts, box: { isNew: true, text: '' } });
    items.push({ key, kind: 'new', i: place.entry.i, k: place.k, lost: place.lost, html: prdCommentHtml(d, opts), sig: prdHash(bare) });
  }
  return items;
}

/* ── a few lines of a file ── */

/* The most rows an excerpt has: a range of at most 60 lines can lie around any number of removed lines (a huge deletion between two
   added ones), and what is drawn must not grow with them. */
const PRD_EXCERPT_ROWS = 80;

/* The lines numbered `from` to `to` on `side` (right: the added and context lines by their new number, left: the removed and
   context lines by their old one), and every line between the first and the last of them, removed ones among them: `{ ks, hunks }`
   (`ks` are the lines' places, `hunks` the hunks they are in), or null when no line of the file is in the range. Past `PRD_EXCERPT_ROWS`
   rows the lines asked for are kept and the others fill what room is left, from the start of each gap; `prDiffExcerptHtml` says where lines were left out. */
function prDiffExcerpt(file, { from, to, side = 'right' }) {
  const left = side === 'left';
  const no = l => (left ? (l.kind === 'del' || l.kind === 'ctx' ? l.old : null) : (l.kind === 'add' || l.kind === 'ctx' ? l.new : null));
  const picked = (file?.all || []).filter(l => l.kind !== 'meta' && no(l) != null && no(l) >= from && no(l) <= to);
  if (!picked.length) return null;
  // The picks, and between two of them the lines that lie there: taken from the start of each gap while there is room, so that
  // what is built never grows with a gap.
  let ks;
  if (picked.length >= PRD_EXCERPT_ROWS) ks = picked.slice(0, PRD_EXCERPT_ROWS).map(l => l.k);
  else {
    ks = [];
    let room = PRD_EXCERPT_ROWS - picked.length;
    picked.forEach((l, i) => {
      if (i) {
        const take = Math.min(l.k - picked[i - 1].k - 1, room);
        for (let k = picked[i - 1].k + 1; k <= picked[i - 1].k + take; k++) ks.push(k);
        room -= take;
      }
      ks.push(l.k);
    });
  }
  return { ks, hunks: new Set(ks.map(k => file.all[k].h)) };
}

/* The lines `ks` of `file` as the diff draws them, without the buttons: a hunk's header again wherever the lines pass into another
   hunk, the annotations of `res` (the file's part of `prDiffResolve`, with `read`) under their lines.
   When `opts.hljs` is supplied, each line is highlighted from its whole hunk (not only the excerpt lines shown). */
function prDiffExcerptHtml(file, ks, res, read, opts = {}) {
  const anns = read?.annotations || [];
  const hunks = new Set();
  for (const k of ks) {
    const l = file.all[k];
    if (l && l.kind !== 'meta') hunks.add(l.h);
  }
  const hl = opts?.hljs && hunks.size ? prdHighlightHunks(file, hunks, opts.hljs) : null;
  const cls = { add: 'prd-a', del: 'prd-d', ctx: 'prd-c' };
  let hunk = null;
  let prev = null;
  return ks.map(k => {
    const l = file.all[k];
    if (!l) return '';
    // Lines between two that are drawn were left out (a cut excerpt): one row says how many.
    const gap = prev != null && k - prev > 1 ? `<div class="prd-l prd-m"><span class="prd-no"></span><span class="prd-sign"></span><span class="prd-code">… ${k - prev - 1} 行省略</span></div>` : '';
    prev = k;
    const head = l.h !== hunk ? `<div class="prd-h">${esc(file.hunks[l.h]?.header || '')}</div>` : '';
    hunk = l.h;
    if (l.kind === 'meta') return `${gap}${head}<div class="prd-l prd-m"><span class="prd-no"></span><span class="prd-sign"></span><span class="prd-code">${prdPlainText(l.text)}</span></div>`;
    const hlLine = hl?.get(l.k);
    const code = hlLine != null ? hlLine : prdPlainText(l.text);
    const line = `<div class="prd-l ${cls[l.kind]}${res?.tint.has(l.k) ? ' prd-tint' : ''}${hlLine != null ? ' is-hl' : ''}" data-prd-i="${l.k}"><span class="prd-no">${prDiffShownNo(l)}</span>`
      + `<span class="prd-sign">${l.kind === 'add' ? '+' : l.kind === 'del' ? '-' : ' '}</span><span class="prd-code">${code}</span></div>`;
    const under = (res?.byLine.get(l.k) || []).map(idx => prdAnnHtml(idx, anns[idx], res.at.get(idx), false, { plain: true })).join('');
    return gap + head + line + under;
  }).join('');
}
