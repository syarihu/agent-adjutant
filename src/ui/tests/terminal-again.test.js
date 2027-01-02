/* A terminal whose connection was lost: the rule (src/ui/terminal-again.js), and how `mountSessionTerminal` (src/ui/terminal.js) and the
   slots follow it, run with `node --test`. Time, the sockets and the page's visibility are the test's. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = name => fs.readFileSync(path.join(__dirname, '..', name), 'utf8');
const rule = read('terminal-again.js');
const terminal = read('terminal.js');
const mountSrc = terminal.match(/function mountSessionTerminal[\s\S]*?\n\}\n(?=\n\/\* A terminal is offered)/)[0];
const endsSrc = terminal.match(/const TERMINAL_ENDS = [\s\S]*?\nfunction terminalEndText[\s\S]*?\n\}\n/)[0];

const pure = vm.createContext({});
vm.runInContext(`${rule}; this.again = termAgain; this.waits = TERM_AGAIN_WAITS_MS; this.lost = TERM_LOST_CODES;`, pure);
const again = over => ({ ...pure.again({ code: 1006, tries: 0, hidden: false, connected: true, running: true, ...over }) });
const WAITS = [...pure.waits];

test('only a lost connection is tried again: an end the server names, and a detach, are ends', () => {
  for (const code of pure.lost) assert.strictEqual(again({ code }).act, 'try', code);
  for (const code of [0, 1000, 1002, 4404, 4410, 4500]) {
    assert.strictEqual(again({ code }).act, 'end', code);
    assert.strictEqual(again({ code, hidden: true }).act, 'end', `${code}, hidden`);
  }
});

test('a session that does not run is not connected to, and a hidden page waits', () => {
  assert.deepStrictEqual(again({ running: false }), { act: 'end' });
  assert.deepStrictEqual(again({ running: false, hidden: true }), { act: 'end' });
  assert.deepStrictEqual(again({ hidden: true, tries: 99 }), { act: 'hold' });
});

test('the tries run out, and a mount that never connected fails at once', () => {
  assert.deepStrictEqual(WAITS.map((_, tries) => again({ tries }).wait), WAITS);
  assert.deepStrictEqual(again({ tries: WAITS.length }), { act: 'end' });
  assert.deepStrictEqual(again({ connected: false }), { act: 'end' });
});

/* A mounted terminal with its clock: `tick(ms)` runs what is due, `hide` / `show` turn the page. */
const mount = async (opts = {}) => {
  let now = 0;
  let id = 0;
  const timers = new Map();
  const listeners = new Set();
  const sockets = [];
  const wrote = [];
  const calls = [];
  const el = () => ({ children: [], setAttribute() {}, appendChild(c) { this.children.push(c); c.remove = () => { this.children = this.children.filter(x => x !== c); }; } });
  const term = { element: el(), cols: 80, rows: 24 };
  class Terminal {
    constructor() { this.unicode = {}; this.element = term.element; }
    get cols() { return term.cols; }
    get rows() { return term.rows; }
    loadAddon() {} open() {} onData() {} onBinary() {} onResize() {} attachCustomKeyEventHandler() {} dispose() {}
    focus() { calls.push('focus'); }
    write(d) { wrote.push(typeof d === 'string' ? d : Buffer.from(d).toString()); }
  }
  class WebSocket {
    static OPEN = 1;
    constructor(url) { this.url = url; this.readyState = 0; this.sent = []; this.closed = false; sockets.push(this); }
    send(d) { this.sent.push(d); }
    close() { this.closed = true; this.readyState = 3; }
    // What the network does.
    opens() { this.readyState = 1; this.onopen(); }
    says(text) { this.onmessage?.({ data: new Uint8Array(Buffer.from(text)).buffer }); }
    answers() { this.onmessage?.({ data: '{"type":"pong"}' }); }
    breaks(code = 1006, reason = '') { this.readyState = 3; this.onclose?.({ code, reason }); }
  }
  const document = {
    hidden: false, createElement: el,
    addEventListener: (_t, f) => listeners.add(f), removeEventListener: (_t, f) => listeners.delete(f),
  };
  const ctx = vm.createContext({
    Terminal, WebSocket, document, TextEncoder, Uint8Array, ArrayBuffer, JSON, encodeURIComponent,
    Date: { now: () => now },
    setTimeout: (f, ms) => { timers.set(++id, { f, at: now + ms }); return id; },
    clearTimeout: t => timers.delete(t),
    requestAnimationFrame: () => 1, cancelAnimationFrame() {},
    loadXterm: () => Promise.resolve(), appShellTerminalOptions: () => ({}), TERMINAL_URL: /x/, openTerminalLink() {},
    FitAddon: { FitAddon: class { fit() { if (opts.size) [term.cols, term.rows] = opts.size; } } },
    Unicode11Addon: { Unicode11Addon: class {} }, WebLinksAddon: { WebLinksAddon: class {} },
    ResizeObserver: class { observe() {} disconnect() {} },
    location: { protocol: 'http:', host: 'x' }, TOKEN: 't', BASE: '/b/a',
  });
  vm.runInContext(`${rule}; ${endsSrc}; ${mountSrc}; this.mount = mountSessionTerminal;`, ctx);
  const t = { sockets, wrote, calls, term, document, listeners, running: true, notice: () => term.element.children.map(c => c.textContent) };
  const container = { classList: { add() {}, remove() {} }, textContent: '', clientWidth: 1, clientHeight: 1, hasAttribute: () => false };
  t.handle = ctx.mount(container, {
    sessionId: 's1', focus: false, running: () => t.running,
    onEnd: code => calls.push(`end ${code}`), onBack: () => { calls.push('back'); opts.onBack?.(t); },
  });
  await new Promise(r => setImmediate(r));
  t.last = () => sockets[sockets.length - 1];
  t.tick = ms => {
    const until = now + ms;
    for (;;) {
      const due = [...timers].filter(([, x]) => x.at <= until).sort((a, b) => a[1].at - b[1].at)[0];
      if (!due) break;
      now = Math.max(now, due[1].at);
      timers.delete(due[0]);
      due[1].f();
    }
    now = until;
  };
  t.turn = hidden => { document.hidden = hidden; for (const f of [...listeners]) f(); };
  t.hide = () => t.turn(true);
  t.show = () => t.turn(false);
  t.live = () => sockets.filter(s => !s.closed && s.readyState < 2).length;
  return t;
};
const connected = async opts => {
  const t = await mount(opts);
  t.last().opens();
  t.last().says('old');
  t.tick(60000);
  return t;
};

test('a connection lost while the page is hidden is made once the page is shown, with no end said and no focus taken', async () => {
  const t = await connected();
  t.hide();
  t.last().breaks();
  t.tick(600000);
  assert.strictEqual(t.sockets.length, 1, 'a hidden page does not try');
  t.show();
  assert.strictEqual(t.sockets.length, 2);
  t.last().opens();
  t.last().says('new ');
  assert.deepStrictEqual(t.wrote, ['old'], 'the old picture stays until the new one is here');
  t.last().says('picture');
  t.tick(80);
  assert.deepStrictEqual(t.wrote, ['old', '\x1bc', 'new ', 'picture']);
  t.last().says('more');
  assert.strictEqual(t.wrote.at(-1), 'more');
  assert.deepStrictEqual(t.calls, []);
  assert.deepStrictEqual(t.notice(), []);
});

test('the size asked for is the one of the terminal as shown on return', async () => {
  const opts = {};
  const t = await connected(opts);
  t.hide();
  t.last().breaks();
  opts.size = [44, 50];
  t.show();
  assert.match(t.last().url, /cols=44&rows=50$/);
});

test('a socket that still looks open when the page is back: closing a moment later, or never answering, ends connected', async () => {
  const late = await connected();
  late.hide();
  late.show();
  assert.strictEqual(late.last().sent.at(-1), '{"type":"ping"}');
  late.last().breaks();
  late.tick(0);
  assert.strictEqual(late.sockets.length, 2);

  const dead = await connected();
  dead.hide();
  dead.show();
  dead.tick(5000);
  assert.strictEqual(dead.sockets.length, 2);
  assert.strictEqual(dead.live(), 1, 'the dead one is let go');

  const queued = await connected();
  queued.hide();
  queued.show();
  queued.last().says('sent before the phone slept');
  assert.strictEqual(queued.handle.type('a'), false, 'output is no answer');
  queued.tick(5000);
  assert.strictEqual(queued.sockets.length, 2);

  const fine = await connected();
  fine.hide();
  fine.show();
  assert.strictEqual(fine.handle.type('a'), false, 'nothing is sent for the person into a socket that may be dead');
  fine.last().answers();
  assert.strictEqual(fine.handle.type('a'), true);
  fine.tick(60000);
  assert.strictEqual(fine.sockets.length, 1);
});

test('an end the server names is said, also as the answer to a try', async () => {
  for (const code of [1000, 4404, 4410, 4500]) {
    const t = await connected();
    t.last().breaks(code);
    t.tick(60000);
    t.hide();
    t.show();
    assert.deepStrictEqual([t.calls, t.sockets.length], [[`end ${code}`], 1], code);
  }
  const t = await connected();
  t.last().breaks();
  t.tick(0);
  t.last().opens();
  t.last().breaks(4410);
  t.tick(60000);
  assert.deepStrictEqual([t.calls, t.sockets.length], [['end 4410'], 2]);
});

test('a server that stays away is asked a few times, then the end is said; the page shown again asks afresh', async () => {
  const t = await connected();
  t.last().breaks();
  for (const wait of WAITS) {
    const before = t.sockets.length;
    t.tick(wait);
    assert.strictEqual(t.sockets.length, before + 1, `after ${wait} ms`);
    assert.deepStrictEqual(t.calls, []);
    t.last().breaks();
  }
  assert.deepStrictEqual(t.calls, ['end 1006']);
  t.tick(600000);
  assert.strictEqual(t.sockets.length, 1 + WAITS.length);
  t.hide();
  t.show();
  assert.deepStrictEqual(t.calls, ['end 1006', 'back']);
  assert.strictEqual(t.sockets.length, 2 + WAITS.length);
});

test('a try that hangs is dropped before the next, and never are there two connections', async () => {
  const t = await connected();
  t.last().breaks();
  t.tick(0);
  for (let i = 0; i < 60; i++) {
    t.tick(1000);
    assert.ok(t.live() <= 1);
  }
  assert.strictEqual(t.live(), 0);
  assert.deepStrictEqual(t.calls, ['end 1006']);
});

test('a try that was under way when the page was hidden is made anew on return', async () => {
  const t = await connected();
  t.last().breaks();
  t.tick(0);
  t.hide();
  t.show();
  assert.deepStrictEqual([t.sockets.length, t.live()], [3, 1]);
});

test('a send stops, and presses no Enter, when the connection was made anew under it', async () => {
  const src = read('work-term-view.js').match(/^async function workSendCore[\s\S]*?^}/m)[0];
  for (const typed of [true, false]) {
    let link = 1;
    const sent = [];
    const went = text => { sent.push(text); link++; return true; };
    const term = { link: () => link, type: went, paste: went, enter: () => went('enter') };
    const notes = [];
    const c = vm.createContext({
      workTerm: { term, board: 'b', sessionId: 's' }, workSendBody: x => x, workSendTooLong: () => false, workTypeFits: () => true,
      workTypeChunks: x => [...x], WORK_TYPE_GAP_MS: 0, WORK_SEND_ENTER_MS: 0, WORK_SEND_MAX_BYTES: 1, WORK_TYPE_MAX_CHARS: 1,
      workSendDrafts: new Map(), workSending: false, setTimeout, note: (...a) => notes.push(a[2]),
    });
    vm.runInContext(`${src}; this.send = workSendCore;`, c);
    const r = await c.send({ box: { value: 'ab' }, buttons: [], withEnter: true, target: { board: 'b', sessionId: 's' }, typed });
    assert.deepStrictEqual([sent, r.entered, notes.length], [[typed ? 'a' : 'ab'], false, 1]);
  }
});

test('connections that are taken and dropped at once count as tries; one that held starts afresh', async () => {
  const t = await connected();
  t.last().breaks();
  for (let i = 0; i < 20 && !t.calls.length; i++) {
    t.tick(8000);
    if (t.last().readyState === 0) { t.last().opens(); t.last().breaks(); }
  }
  assert.deepStrictEqual(t.calls, ['end 1006']);
  assert.strictEqual(t.sockets.length, 1 + WAITS.length);

  const held = await connected();
  for (let i = 0; i < 20; i++) {
    held.last().breaks();
    held.tick(0);
    held.last().opens();
    held.tick(10000);
  }
  assert.deepStrictEqual(held.calls, []);
});

test('a session that stopped meanwhile, and a terminal taken down, are not connected to', async () => {
  const stopped = await connected();
  stopped.last().breaks();
  stopped.tick(0);
  stopped.last().breaks();
  stopped.running = false;
  stopped.tick(60000);
  assert.deepStrictEqual([stopped.calls, stopped.sockets.length], [['end 1006'], 2]);

  const gone = await connected();
  gone.last().breaks();
  gone.handle.dispose();
  gone.tick(60000);
  gone.hide();
  gone.show();
  assert.deepStrictEqual([gone.calls, gone.sockets.length, gone.listeners.size], [[], 1, 0]);

  // The redraw that uncovers the picture finds another selection and takes the terminal down.
  const moved = await mount({ onBack: t => t.handle.dispose() });
  moved.last().breaks();
  moved.hide();
  moved.show();
  assert.deepStrictEqual([moved.calls, moved.sockets.length], [['end 1006', 'back'], 1]);
});

test('a first connection that fails is said at once', async () => {
  const t = await mount();
  t.last().breaks();
  t.tick(60000);
  assert.deepStrictEqual([t.calls, t.sockets.length], [['end 1006'], 1]);
});

test('a try that takes a while says so over the picture, and stops saying it', async () => {
  const t = await connected();
  t.last().breaks();
  t.tick(999);
  assert.deepStrictEqual(t.notice(), []);
  t.tick(1);
  assert.deepStrictEqual(t.notice(), ['ターミナルにつなぎ直しています…']);
  t.last().opens();
  t.last().says('x');
  t.tick(80);
  assert.deepStrictEqual(t.notice(), []);

  // Nothing is being tried while the page is hidden, so nothing says so when it comes back.
  const hidden = await connected();
  hidden.hide();
  hidden.last().breaks();
  hidden.tick(5000);
  hidden.show();
  assert.deepStrictEqual(hidden.notice(), []);
});

test('the connection has a number of its own, so a send can tell that it changed', async () => {
  const t = await connected();
  const was = t.handle.link();
  t.last().breaks();
  assert.strictEqual(t.handle.type('a'), false);
  t.tick(0);
  assert.notStrictEqual(t.handle.link(), was);
});

test('every slot asks the page whether its session runs, and uncovers the picture when it is connected again', () => {
  const fn = (file, name) => read(file).match(new RegExp(`^function ${name}[\\s\\S]*?^}`, 'm'))[0];
  const mounts = [];
  const c = vm.createContext({
    isCoarsePointer: () => true, keepScreen() {}, encodeURIComponent,
    boardTerminalReady: s => !!s?.present && c.available, sessionInTmux: s => !!s?.present, available: true, prReaderOpen: rec => !!rec?.open,
    mountSessionTerminal: (_h, o) => { mounts.push(o); return { dispose() {} }; },
  });
  vm.runInContext(['syncTermSlot', 'termSlotBack', 'disposeTermSlot'].map(n => fn('task-panel.js', n)).join('\n') + fn('pr-panel.js', 'syncReaderTerm'), c);
  const slot = () => ({ host: () => ({}), base: () => '', drawn: 0, redraw() { this.drawn++; }, taskId: null, sessionId: null, term: null, ended: null });
  const check = (s, sync) => {
    sync(true);
    const o = mounts.pop();
    assert.strictEqual(o.running(), true);
    // A server that has just started says it has no tmux until it has looked: the session still runs.
    c.available = false;
    sync(true);
    assert.strictEqual(o.running(), true);
    c.available = true;
    o.onEnd(1006, '');
    assert.strictEqual(s.ended, 1006);
    o.onBack();
    assert.deepStrictEqual([s.ended, s.drawn], [null, 2]);
    sync(false);
    assert.strictEqual(o.running(), false);
    assert.strictEqual(mounts.length, 0);
    c.disposeTermSlot(s);
    o.onBack();
    assert.strictEqual(s.drawn, 2, 'a terminal that was taken down draws nothing');
  };
  const a = slot();
  check(a, present => c.syncTermSlot(a, 'b/s1', { id: 's1', present }, 'term'));
  const b = slot();
  check(b, open => c.syncReaderTerm(b, { id: 'o/r#1', open, ai: { sessionId: 'x' } }, 'pr:o/r#1/x'));
});
