/* The Markdown viewer panel (src/ui/markdown-side.js, the pure half, and markdown-side-view.js, the page's half), run with `node --test`.
   The pure half is run as the page loads it; the page's half runs against a small stand-in for the strip, the page and the network. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const plain = v => JSON.parse(JSON.stringify(v));

const pure = vm.createContext({});
vm.runInContext(read('util.js'), pure);
vm.runInContext(read('markdown-side.js'), pure);
const M = vm.runInContext('({ mvNew, mvFileOf, mvOpen, mvAgain, mvShut, mvLoaded, mvFailed, mvUrl, mvTitle, mvErrorText, MV_UNREADABLE })', pure);

const file = (over = {}) => ({ base: '/b/acme', sessionId: 'worker-x', path: 'docs/a.md', ...over });
const read1 = (over = {}) => ({ path: 'docs/a.md', text: '# A', modified: 1700000000, ...over });

test('a file names a session and a path, and nothing else is a file', () => {
  assert.deepStrictEqual(plain(M.mvFileOf(file())), file());
  assert.strictEqual(M.mvFileOf(file({ sessionId: ' ' })), null);
  assert.strictEqual(M.mvFileOf(file({ path: '' })), null);
  assert.strictEqual(M.mvFileOf(null), null);
  assert.strictEqual(M.mvFileOf({ sessionId: 's', path: 'a.md' }).base, '');
  assert.strictEqual(M.mvFileOf(file({ path: 5 })), null);
});

test('the address is the session\'s and carries the path encoded, never the token', () => {
  const url = M.mvUrl(file({ sessionId: 'worker-a/b c', path: 'docs/日本 語?#.md' }));
  assert.strictEqual(url, '/b/acme/api/sessions/worker-a%2Fb%20c/markdown?path=docs%2F%E6%97%A5%E6%9C%AC%20%E8%AA%9E%3F%23.md');
  assert.ok(!url.includes('token'));
});

test('opening a file replaces the one that was open and takes a new number; the answer under the old number is dropped', () => {
  const a = M.mvOpen(M.mvNew(), file());
  assert.strictEqual(a.status, 'loading');
  const b = M.mvOpen(a, file({ path: 'docs/b.md' }));
  assert.ok(b.seq > a.seq);
  assert.strictEqual(M.mvLoaded(b, a.seq, read1()), b);
  assert.strictEqual(M.mvFailed(b, a.seq, 'x'), b);
  const done = M.mvLoaded(b, b.seq, read1({ path: 'docs/b.md', text: 'B' }));
  assert.strictEqual(done.status, 'ready');
  assert.strictEqual(done.text, 'B');
  assert.strictEqual(M.mvTitle(done), 'docs/b.md');
  // Another file's text is not carried: it goes when the other is asked for.
  assert.strictEqual(M.mvOpen(done, file()).text, '');
});

test('the title is what was asked for until the server says the path below the worktree', () => {
  const a = M.mvOpen(M.mvNew(), file({ path: '/abs/wt/docs/a.md' }));
  assert.strictEqual(M.mvTitle(a), '/abs/wt/docs/a.md');
  assert.strictEqual(M.mvTitle(M.mvLoaded(a, a.seq, read1())), 'docs/a.md');
  assert.strictEqual(M.mvTitle(M.mvNew()), '');
});

test('closing drops an answer still on its way, and nothing is kept', () => {
  const a = M.mvOpen(M.mvNew(), file());
  const shut = M.mvShut(a);
  assert.strictEqual(shut.file, null);
  assert.strictEqual(shut.status, 'idle');
  assert.strictEqual(M.mvLoaded(shut, a.seq, read1()), shut);
  assert.strictEqual(M.mvFailed(shut, a.seq, 'x'), shut);
  assert.strictEqual(M.mvAgain(shut), shut);
});

test('asking again keeps what is on screen until the answer, and drops the answer to the earlier ask', () => {
  const a = M.mvLoaded(M.mvOpen(M.mvNew(), file()), 1, read1());
  const again = M.mvAgain(a);
  assert.strictEqual(again.status, 'loading');
  assert.strictEqual(again.text, '# A');
  assert.strictEqual(M.mvLoaded(again, a.seq, read1({ text: 'old' })), again);
  assert.strictEqual(M.mvLoaded(again, again.seq, read1({ text: 'new' })).text, 'new');
});

test('a failure clears the text and says why; an answer that is not a file is a failure', () => {
  const a = M.mvLoaded(M.mvOpen(M.mvNew(), file()), 1, read1());
  const failed = M.mvFailed(M.mvAgain(a), 2, '見つかりません');
  assert.deepStrictEqual([failed.status, failed.text, failed.error], ['error', '', '見つかりません']);
  const bad = M.mvLoaded(M.mvOpen(M.mvNew(), file()), 1, { text: 5 });
  assert.strictEqual(bad.status, 'error');
  assert.strictEqual(M.mvLoaded(M.mvOpen(M.mvNew(), file()), 1, read1({ modified: 'x' })).modified, null);
});

test('each refusal of the file is worded by its reason, and the one outside the worktree says so', () => {
  const words = (status, reason, error = 'x') => M.mvErrorText(status, { reason, error });
  assert.match(words(403, 'outside'), /worktree の外/);
  assert.match(words(413, 'too-large'), /1 MiB/);
  assert.match(words(404, 'no-session'), /セッション/);
  assert.match(words(404, 'not-found'), /ファイルが見つかりません/);
  assert.match(words(400, 'not-utf8'), /UTF-8/);
  assert.match(words(400, 'not-regular'), /通常のファイル/);
  assert.match(words(400, 'not-markdown'), /\.md/);
  assert.match(words(400, 'bad-path'), /パス/);
});

test('an answer with no reason known (a refused token, a server of another version) is shown as the server said it, never as a refusal of the file', () => {
  const text = M.mvErrorText(403, { error: 'bad or missing token' });
  assert.ok(!/worktree の外/.test(text));
  assert.match(text, /bad or missing token/);
  assert.match(M.mvErrorText(403, { error: 'x', reason: 'something-new' }), /読めませんでした（x）/);
  assert.match(M.mvErrorText(403, { error: 'x', reason: '__proto__' }), /読めませんでした（x）/);
  assert.match(M.mvErrorText(500, undefined), /HTTP 500/);
  assert.match(M.mvErrorText(500, null), /HTTP 500/);
});

/* ── the page's half ── */

function fakeEl() {
  const listeners = {};
  const el = {
    dataset: {}, scrollTop: 0, textContent: '', title: '', _html: '', nodes: {}, focused: 0, classes: [],
    get innerHTML() { return el._html; },
    set innerHTML(v) { el._html = v; el.nodes = {}; },
    classList: { add: (...c) => el.classes.push(...c) },
    addEventListener(t, fn) { (listeners[t] ||= []).push(fn); },
    fire(t, e) { (listeners[t] || []).forEach(fn => fn(e)); },
    focus() { el.focused++; },
    querySelector(sel) {
      if (sel === '.wk-mv-err' && !el._html.includes('wk-mv-err')) return null;
      return (el.nodes[sel] ||= { textContent: '' });
    },
  };
  return el;
}

function viewPage() {
  const requests = [];
  const calls = { present: [], close: [], opens: [] };
  const host = fakeEl();
  const title = { textContent: '', title: '' };
  const body = fakeEl();
  host.querySelector = sel => (sel === '.qd-title' ? title : sel === '.qd-body' ? body : null);
  let registered = null;
  const c = vm.createContext({
    TOKEN: 'tok',
    encodeURIComponent,
    fetch: (url, opts) => new Promise((resolve, reject) => requests.push({ url, opts, resolve, reject })),
    sideToolsRegister: reg => { registered = reg; return { setPresent: on => calls.present.push(on), close: o => calls.close.push(o) }; },
    sideToolsOpen: (id, o) => { calls.opens.push([id, o]); if (!vm.runInContext('mvSide.open', c)) registered.show({}, o); return true; },
  });
  vm.runInContext(read('util.js'), c);
  vm.runInContext(read('markdown-side.js'), c);
  vm.runInContext(read('markdown-side-view.js'), c);
  registered.mount(host);
  const answer = (i, status, json) => requests[i].resolve({ ok: status === 200, status, json: () => Promise.resolve(json) });
  const settle = () => new Promise(r => setImmediate(r));
  const click = sel => host.fire('click', { target: { closest: s => (s === sel ? {} : null) } });
  return { c, host, title, body, requests, calls, registered, answer, settle, click, run: code => vm.runInContext(code, c) };
}

test('the panel is optional, registered as the viewer, with the buttons named for a reader', () => {
  const p = viewPage();
  assert.strictEqual(p.registered.id, 'markdown');
  assert.strictEqual(p.registered.optional, true);
  assert.ok(p.registered.label.trim());
  assert.ok(p.registered.icon.trim());
  assert.match(p.host._html, /data-mv-reload[^>]*aria-label="再読み込み"/);
  assert.match(p.host._html, /data-mv-close[^>]*aria-label="ファイルを閉じる"/);
  assert.strictEqual((p.host._html.match(/aria-hidden="true"/g) || []).length, 2);
});

test('opening a file makes the icon present, opens the panel without the keyboard, and reads it once with the token in a header', async () => {
  const p = viewPage();
  assert.strictEqual(p.run("mvOpenFile({ base: '/b/x', sessionId: 'w1', path: 'docs/a.md' })"), true);
  assert.deepStrictEqual(plain(p.calls.present), [true]);
  assert.deepStrictEqual(plain(p.calls.opens), [['markdown', { focus: false }]]);
  assert.strictEqual(p.requests.length, 1, 'shown and opened ask for it once');
  assert.strictEqual(p.requests[0].url, '/b/x/api/sessions/w1/markdown?path=docs%2Fa.md');
  assert.deepStrictEqual(plain(p.requests[0].opts), { headers: { 'X-Adjutant-Token': 'tok' } });
  assert.ok(!p.requests[0].url.includes('tok'));
  assert.match(p.body._html, /読み込み中/);
  p.answer(0, 200, { path: 'docs/a.md', text: '# 見出し\n\n本文 <b>x</b>', modified: 1 });
  await p.settle();
  assert.strictEqual(p.title.textContent, 'docs/a.md');
  assert.match(p.body._html, /<h3>見出し<\/h3>/);
  assert.ok(!p.body._html.includes('<b>'), 'the text is escaped by md');
});

test('opening another file replaces it, and the answer to the first, arriving late, is dropped', async () => {
  const p = viewPage();
  p.run("mvOpenFile({ base: '', sessionId: 'w1', path: 'a.md' })");
  p.run("mvOpenFile({ base: '', sessionId: 'w2', path: 'b.md' })");
  assert.strictEqual(p.requests.length, 2);
  assert.ok(p.requests[1].url.includes('/w2/'));
  p.answer(1, 200, { path: 'b.md', text: 'B' });
  await p.settle();
  p.answer(0, 200, { path: 'a.md', text: 'A' });
  await p.settle();
  assert.strictEqual(p.title.textContent, 'b.md');
  assert.ok(p.body._html.includes('<p>B</p>'));
  assert.ok(!p.body._html.includes('<p>A</p>'));
  assert.deepStrictEqual(plain(p.run('mvSide.state.file')), { base: '', sessionId: 'w2', path: 'b.md' });
});

test('closing the file clears it, takes the icon away, and drops an answer still on its way', async () => {
  const p = viewPage();
  p.run("mvOpenFile({ base: '', sessionId: 'w1', path: 'a.md' })");
  p.click('[data-mv-close]');
  assert.deepStrictEqual(plain(p.calls.present), [true, false]);
  assert.strictEqual(p.run('mvSide.state.file'), null);
  p.answer(0, 200, { path: 'a.md', text: 'late' });
  await p.settle();
  assert.ok(!p.body._html.includes('late'));
  assert.strictEqual(p.title.textContent, '');
});

test('Escape and hiding keep the file, and showing again reads it again', async () => {
  const p = viewPage();
  p.run("mvOpenFile({ base: '', sessionId: 'w1', path: 'a.md' })");
  p.answer(0, 200, { path: 'a.md', text: 'one' });
  await p.settle();
  const esc = { key: 'Escape', isComposing: false, keyCode: 27, preventDefault() { esc.prevented = true; }, stopPropagation() {} };
  p.host.fire('keydown', esc);
  assert.ok(esc.prevented);
  assert.deepStrictEqual(plain(p.calls.close), [{ focus: true }]);
  assert.deepStrictEqual(plain(p.calls.present), [true], 'Escape does not take the icon away');
  p.registered.hide();
  assert.ok(p.run('mvSide.state.file'));
  p.registered.show({}, {});
  assert.strictEqual(p.requests.length, 2);
  p.answer(1, 200, { path: 'a.md', text: 'two' });
  await p.settle();
  assert.match(p.body._html, /two/);
  // An IME's Escape is not ours.
  const ime = { key: 'Escape', isComposing: true, preventDefault() { throw new Error('taken'); }, stopPropagation() {} };
  p.host.fire('keydown', ime);
});

test('another session being selected leaves the file alone, and reload asks the session the file came from', async () => {
  const p = viewPage();
  p.run("mvOpenFile({ base: '/b/x', sessionId: 'w1', path: 'a.md' })");
  p.answer(0, 200, { path: 'a.md', text: 'one' });
  await p.settle();
  p.registered.select({ board: 'b', slug: '', task: 'T-2', session: 'w9' });
  assert.strictEqual(p.run('mvSide.state.file.sessionId'), 'w1');
  p.click('[data-mv-reload]');
  assert.strictEqual(p.requests.length, 2);
  assert.strictEqual(p.requests[1].url, '/b/x/api/sessions/w1/markdown?path=a.md');
});

test('a refusal is shown in the body as text, and the outside-the-worktree one says so', async () => {
  const p = viewPage();
  p.run("mvOpenFile({ base: '', sessionId: 'w1', path: '/etc/passwd.md' })");
  p.answer(0, 403, { error: '<b>x</b>', reason: 'outside' });
  await p.settle();
  assert.match(p.body._html, /role="alert"/);
  assert.ok(!p.body._html.includes('<b>'));
  assert.match(p.body.nodes['.wk-mv-err'].textContent, /worktree の外/);
  assert.strictEqual(p.title.textContent, '/etc/passwd.md');
});

test('a refusal with no known reason shows the server\'s own text as text: markup in it is never parsed', async () => {
  for (const [status, answer] of [[500, { error: '<img src=x onerror=alert(1)>' }], [403, { error: '<b>token</b>', reason: 'new-reason' }]]) {
    const p = viewPage();
    p.run("mvOpenFile({ base: '', sessionId: 'w1', path: 'a.md' })");
    p.answer(0, status, answer);
    await p.settle();
    assert.ok(!p.body._html.includes('<img') && !p.body._html.includes('<b>'), p.body._html);
    const shown = p.body.nodes['.wk-mv-err'].textContent;
    assert.ok(shown.includes(answer.error), shown);
    assert.ok(!/worktree の外/.test(shown));
  }
});

test('a read that fails on the way is shown, and a file that names nothing is not opened', async () => {
  const p = viewPage();
  assert.strictEqual(p.run("mvOpenFile({ sessionId: '', path: 'a.md' })"), false);
  assert.strictEqual(p.requests.length, 0);
  p.run("mvOpenFile({ base: '', sessionId: 'w1', path: 'a.md' })");
  p.requests[0].reject(new Error('boom'));
  await p.settle();
  assert.match(p.body.nodes['.wk-mv-err'].textContent, /boom/);
});

test('where the strip will not open it, nothing is left behind', () => {
  const p = viewPage();
  p.c.sideToolsOpen = () => false;
  assert.strictEqual(p.run("mvOpenFile({ base: '', sessionId: 'w1', path: 'a.md' })"), false);
  assert.deepStrictEqual(plain(p.calls.present), [true, false]);
  assert.strictEqual(p.run('mvSide.state.file'), null);
  assert.strictEqual(p.requests.length, 0);
});

test('the options each terminal is really mounted with: only the middle terminal has a Markdown path handler, bound to its session and board', () => {
  // The slots and the mounting functions are the page's own, run with the page's globals stood in for.
  const decl = (file, re) => read(file).match(re)[0];
  const mounts = [];
  const calls = { open: [], note: [] };
  const state = { on: true };
  const c = vm.createContext({
    BASE: '/b/x', wk: () => ({}), document: { getElementById: () => ({}) }, renderWorkTerm() {}, renderTaskPanel() {}, workTermMayTakeFocus: () => true,
    boardTerminalReady: () => true, sessionInTmux: () => true, disposeTermSlot() {}, keepScreen() {}, prReaderOpen: () => true, encodeURIComponent,
    mountSessionTerminal: (_host, opts) => { mounts.push(opts); return {}; },
    sideToolsOn: () => state.on, mvOpenFile: f => calls.open.push(JSON.parse(JSON.stringify(f))), note: (...a) => calls.note.push(a),
  });
  vm.runInContext(`${decl('work-term-draw.js', /^const workTerm = \{[\s\S]*?\} \};/m)}\n${decl('core.js', /^const panelTerm = \{[\s\S]*?\};/m)}\n${decl('task-panel.js', /^function syncTermSlot[\s\S]*?^}/m)}\n${decl('pr-panel.js', /^function syncReaderTerm[\s\S]*?^}/m)}`, c);
  const mountedWith = code => { mounts.length = 0; vm.runInContext(code, c); return mounts[0]; };

  const work = mountedWith("syncTermSlot(workTerm, 'b/s1', { id: 's1' }, 'term')");
  assert.strictEqual(typeof work.onMarkdownPath, 'function');
  work.onMarkdownPath('docs/a.md');
  assert.deepStrictEqual(calls.open, [{ sessionId: 's1', base: '/b/x', path: 'docs/a.md' }]);
  // Where the strip is not there the person is told, and nothing is opened.
  state.on = false;
  work.onMarkdownPath('docs/b.md');
  assert.strictEqual(calls.open.length, 1);
  assert.strictEqual(calls.note.length, 1);

  const panel = mountedWith("syncTermSlot(panelTerm, 'b/s1', { id: 's1' }, 'term')");
  assert.ok(panel, 'the task panel mounted a terminal');
  assert.ok(!panel.onMarkdownPath);

  const reader = mountedWith("syncReaderTerm({ host: () => ({}), taskId: null, reconnect: false, term: null, redraw() {} }, { id: 'o/r#1', ai: { sessionId: 'x' } }, 'pr:o/r#1')");
  assert.ok(reader, 'the review reader mounted a terminal');
  assert.ok(!reader.onMarkdownPath);
});

test('an answer that cannot be read is said so in the panel, whatever the status: not JSON, not a file, or a failure that says nothing', async () => {
  for (const [status, body] of [[200, undefined], [200, { path: 'a.md' }], [200, { text: 5, path: 'a.md' }], [200, null]]) {
    const p = viewPage();
    p.run("mvOpenFile({ base: '', sessionId: 'w1', path: 'a.md' })");
    p.requests[0].resolve({ ok: true, status, json: () => (body === undefined ? Promise.reject(new SyntaxError('bad json')) : Promise.resolve(body)) });
    await p.settle();
    assert.match(p.body._html, /role="alert"/, JSON.stringify(body));
    assert.match(p.body.nodes['.wk-mv-err'].textContent, /応答を読めませんでした/, JSON.stringify(body));
  }
  // A refusal whose body is not JSON has no words of its own: the status is said.
  const q = viewPage();
  q.run("mvOpenFile({ base: '', sessionId: 'w1', path: 'a.md' })");
  q.requests[0].resolve({ ok: false, status: 502, json: () => Promise.reject(new SyntaxError('x')) });
  await q.settle();
  assert.match(q.body.nodes['.wk-mv-err'].textContent, /HTTP 502/);
  assert.match(M.mvFailed(M.mvOpen(M.mvNew(), file()), 1, '').error, /応答を読めませんでした/);
});

test('an unchanged file read again is not rendered again', async () => {
  const p = viewPage();
  p.run("mvOpenFile({ base: '', sessionId: 'w1', path: 'a.md' })");
  p.answer(0, 200, { path: 'a.md', text: '# A' });
  await p.settle();
  let calls = 0;
  const real = p.c.md;
  p.c.md = (...a) => { calls++; return real(...a); };
  p.click('[data-mv-reload]');
  p.answer(1, 200, { path: 'a.md', text: '# A' });
  await p.settle();
  assert.strictEqual(calls, 0, 'md ran for an unchanged file');
  p.click('[data-mv-reload]');
  p.answer(2, 200, { path: 'a.md', text: '# B' });
  await p.settle();
  assert.strictEqual(calls, 1);
});

test('an empty file is a loaded document: reading it again is not a flash of loading, nor drawn again', async () => {
  const p = viewPage();
  p.run("mvOpenFile({ base: '', sessionId: 'w1', path: 'empty.md' })");
  p.answer(0, 200, { path: 'empty.md', text: '' });
  await p.settle();
  assert.match(p.body._html, /空のファイルです/);
  assert.ok(!p.body._html.includes('読み込み中'));
  const sig = p.body.dataset.sig;
  p.click('[data-mv-reload]');
  assert.ok(!p.body._html.includes('読み込み中'), 'the empty document stays while it is read again');
  assert.strictEqual(p.body.dataset.sig, sig);
  assert.strictEqual(M.mvLoaded(M.mvOpen(M.mvNew(), file()), 1, read1({ text: '' })).loaded, true);
  assert.strictEqual(M.mvOpen(M.mvLoaded(M.mvOpen(M.mvNew(), file()), 1, read1()), file()).loaded, false);
});

test('reload while a read is on its way does nothing, and works again once it has answered', async () => {
  const p = viewPage();
  p.run("mvOpenFile({ base: '', sessionId: 'w1', path: 'a.md' })");
  assert.strictEqual(p.requests.length, 1);
  p.click('[data-mv-reload]');
  p.click('[data-mv-reload]');
  assert.strictEqual(p.requests.length, 1, 'a second read was started');
  p.answer(0, 200, { path: 'a.md', text: 'one' });
  await p.settle();
  p.click('[data-mv-reload]');
  assert.strictEqual(p.requests.length, 2);
  // A read that fails ends the wait too.
  p.requests[1].reject(new Error('boom'));
  await p.settle();
  p.click('[data-mv-reload]');
  assert.strictEqual(p.requests.length, 3);
});

test('a read has a time limit where the browser has one, so a read that never answers does not block reload for ever', () => {
  const p = viewPage();
  p.c.AbortSignal = { timeout: ms => ({ after: ms }) };
  p.run("mvOpenFile({ base: '', sessionId: 'w1', path: 'a.md' })");
  assert.deepStrictEqual(plain(p.requests[0].opts.signal), { after: 30000 });
});

test('a file with CRLF or lone CR line ends is drawn as a heading and a list', async () => {
  for (const text of ['# Title\r\n- item\r\n', '# Title\r- item\r', '# Title\n- item\n']) {
    const p = viewPage();
    p.run("mvOpenFile({ base: '', sessionId: 'w1', path: 'a.md' })");
    p.answer(0, 200, { path: 'a.md', text });
    await p.settle();
    assert.match(p.body._html, /<h3>Title<\/h3>/, JSON.stringify(text));
    assert.match(p.body._html, /<ul><li>item<\/li><\/ul>/, JSON.stringify(text));
  }
});
