/* Slash-skill completion in the chat composer (src/ui/persona-chat.js, persona-chat-view.js, motion.js). Run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const uiDir = path.join(__dirname, '..');
const read = file => fs.readFileSync(path.join(uiDir, file), 'utf8');

function loadPure() {
  const ctx = vm.createContext({
    isCoarsePointer: () => false,
    md: s => s,
    mdAutoLinks: s => s,
    pad2: n => String(n).padStart(2, '0'),
    personaName: p => p?.name || '',
    personaIconHtml: () => '',
  });
  for (const file of ['util.js', 'persona.js', 'persona-chat.js']) {
    vm.runInContext(read(file), ctx, { filename: file });
  }
  return ctx;
}

test('personaChatSkillQuery only matches leading / without spaces or extra slashes', () => {
  const c = loadPure();
  assert.equal(c.personaChatSkillQuery('/'), '');
  assert.equal(c.personaChatSkillQuery('/sample'), 'sample');
  assert.equal(c.personaChatSkillQuery('/ns:tool'), 'ns:tool');
  assert.equal(c.personaChatSkillQuery('/Users/x'), null);
  assert.equal(c.personaChatSkillQuery('/sample arg'), null);
  assert.equal(c.personaChatSkillQuery('hello /sample'), null);
  assert.equal(c.personaChatSkillQuery('/\n'), null);
  assert.equal(c.personaChatSkillQuery(''), null);
});

test('personaChatFilterSkills matches name before description in English and Japanese, recents first when empty', () => {
  const c = loadPure();
  const skills = [
    { name: 'alpha', description: 'Check logs for errors' },
    { name: 'beta', description: 'Run alpha checks and テスト' },
    { name: 'alpha-two', description: 'Second alpha helper' },
    { name: 'gamma', description: 'ドキュメントを校正する' },
  ];

  // Empty query puts recents first
  const empty = c.personaChatFilterSkills(skills, '', ['gamma', 'beta']);
  assert.deepEqual(Array.from(empty, s => s.name), ['gamma', 'beta', 'alpha', 'alpha-two']);

  // Name prefix > name substring > description substring
  const alpha = c.personaChatFilterSkills(skills, 'alpha', []);
  assert.deepEqual(Array.from(alpha, s => s.name), ['alpha', 'alpha-two', 'beta']);

  // Japanese description match
  const jp = c.personaChatFilterSkills(skills, '校正', []);
  assert.deepEqual(Array.from(jp, s => s.name), ['gamma']);
  const jp2 = c.personaChatFilterSkills(skills, 'テスト', []);
  assert.deepEqual(Array.from(jp2, s => s.name), ['beta']);

  // Case-insensitive
  const upper = c.personaChatFilterSkills(skills, 'GAM', []);
  assert.deepEqual(Array.from(upper, s => s.name), ['gamma']);
});

test('personaChatNormalizeSkills validates names, cuts long descriptions, and escapes HTML', () => {
  const c = loadPure();
  const longDesc = 'あ'.repeat(300) + '\nsecond line';
  const normalized = c.personaChatNormalizeSkills([
    { name: 'bad name', description: 'skip' },
    { name: 'bad/slash', description: 'skip' },
    { name: '<b>xss</b>', description: 'slash rejected' },
    { name: 'good', description: longDesc },
    { name: 'good', description: 'duplicate ignored' },
    { name: '<script>', description: '<img src=x onerror=alert(1)>' },
  ]);
  assert.equal(normalized.length, 2);
  assert.equal([...normalized[0].description].length, 240);
  assert.ok(normalized[0].description.endsWith('…'));

  const html = c.personaChatSkillListHtml(normalized, 0, { id: 'pc' });
  assert.ok(html.includes('role="option"'));
  assert.ok(html.includes('aria-selected="true"'));
  assert.ok(html.includes('id="pc-skill-0"'));
  assert.ok(!html.includes('<img src=x'));
  assert.ok(html.includes('&lt;img src=x onerror=alert(1)&gt;'));
  assert.ok(html.includes('&lt;script&gt;'));
});

test('personaChatRecordRecentSkill moves to front and caps length', () => {
  const c = loadPure();
  let recents = c.personaChatRecordRecentSkill([], 'a', 3);
  recents = c.personaChatRecordRecentSkill(recents, 'b', 3);
  recents = c.personaChatRecordRecentSkill(recents, 'c', 3);
  recents = c.personaChatRecordRecentSkill(recents, 'a', 3);
  assert.deepEqual(Array.from(recents), ['a', 'c', 'b']);
  recents = c.personaChatRecordRecentSkill(recents, 'd', 3);
  assert.deepEqual(Array.from(recents), ['d', 'a', 'c']);
});

test('personaChatSentSkill only recognizes known skills', () => {
  const c = loadPure();
  const known = [{ name: 'alpha', description: '' }];
  assert.equal(c.personaChatSentSkill('/alpha', known), 'alpha');
  assert.equal(c.personaChatSentSkill('/alpha some args', known), 'alpha');
  assert.equal(c.personaChatSentSkill('/unknown', known), '');
  assert.equal(c.personaChatSentSkill('/Users/x', known), '');
  assert.equal(c.personaChatSentSkill('hi /alpha', known), '');
});

test('narrowSwipeBlockedTarget ignores touches inside .pc-skills', () => {
  const ctx = vm.createContext({
    document: { activeElement: null },
    window: { getSelection: () => null },
  });
  vm.runInContext(read('motion.js'), ctx, { filename: 'motion.js' });
  const inSkills = { tagName: 'BUTTON', closest: sel => (sel.includes('.pc-skills') ? {} : null) };
  const outside = { tagName: 'DIV', closest: () => null };
  assert.equal(ctx.narrowSwipeBlockedTarget(inSkills), true);
  assert.equal(ctx.narrowSwipeBlockedTarget(outside), false);
});

test('persona-chat-view handles IME, navigation, Tab accept, Escape dismiss, session switch, and non-claude agents', async () => {
  const listeners = {};
  const attrs = new Map([['aria-expanded', 'false']]);
  let focused = false;
  let sends = 0;
  let apiCalls = [];
  let apiQueue = [];
  const box = {
    value: '',
    disabled: false,
    selectionStart: 0,
    selectionEnd: 0,
    isConnected: true,
    classList: { toggle() {} },
    getAttribute: k => attrs.get(k) ?? null,
    setAttribute: (k, v) => attrs.set(k, String(v)),
    removeAttribute: k => attrs.delete(k),
    matches: sel => sel === '.pc-input',
    focus() { focused = true; },
    setSelectionRange(a, b) { this.selectionStart = a; this.selectionEnd = b; },
  };
  const pop = {
    hidden: true,
    innerHTML: '',
    scrollTop: 0,
    style: {},
    querySelectorAll: () => [],
    getBoundingClientRect: () => ({ top: 400, bottom: 500 }),
  };
  const foot = { getBoundingClientRect: () => ({ top: 420, bottom: 500 }) };
  const el = {
    innerHTML: '',
    style: { paddingTop: '' },
    getBoundingClientRect: () => ({ top: 60, bottom: 500 }),
    querySelector: sel => {
      if (sel === '.pc-input') return box;
      if (sel === '.pc-skills') return pop;
      if (sel === '.pc-foot') return foot;
      if (sel === '.pc-status') return { isConnected: true, textContent: '' };
      if (sel === '.pc') return { dataset: { key: 'b/s1' }, getAttribute: () => '', setAttribute() {}, querySelector: q => (q === '.pc-input' ? box : null) };
      return null;
    },
    addEventListener(type, fn) { listeners[type] = fn; },
    querySelectorAll: () => [],
  };
  const store = new Map();
  const view = vm.createContext({
    CSS: { escape: s => s },
    enc: encodeURIComponent,
    document: { activeElement: null, hidden: false, addEventListener() {}, querySelector: () => null },
    window: {},
    localStorage: { getItem: k => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) },
    isCoarsePointer: () => false,
    md: s => s,
    mdAutoLinks: s => s,
    pad2: n => String(n).padStart(2, '0'),
    personaName: p => p?.name || '',
    personaIconHtml: () => '',
    STATE_LABEL: {},
    TOKEN: '',
    prefs: { sessionChat: true },
    work: { doc: null, open: null },
    workTerm: { term: {}, board: 'b', sessionId: 's1', ended: null },
    workSending: false,
    workSendDrafts: new Map(),
    workAskEl: () => null,
    workSendWhy: () => '',
    restingState: () => 'done',
    sessionState: () => 'done',
    stateNow: () => ({}),
    wk: id => (id === 'wk-term-chat' ? el : null),
    api(url) {
      apiCalls.push(url);
      return new Promise(resolve => apiQueue.push({ url, resolve }));
    },
    workSendCore: async () => { sends++; return { went: true, entered: true }; },
    setTimeout,
    clearTimeout,
    note() {},
  });
  for (const file of ['util.js', 'persona.js', 'persona-chat.js', 'persona-chat-view.js']) {
    vm.runInContext(read(file), view, { filename: file });
  }
  vm.runInContext(`
    pcAvail = { key: 'b/s1', board: 'b', sessionId: 's1', s: { agent: 'claude', present: true, agentSession: { status: 'done' } }, name: 'きつね' };
    pcShell = {
      key: 'b/s1', board: 'b', sessionId: 's1', draftKey: 'b/s1', name: 'きつね',
      suggestion: '', suggestionReq: 0, suggestionInFlight: false,
      skills: null, skillsInFlight: false, skillsReq: 0, skillsFetchedAt: 0, skillsTalkLast: 0,
      skillOpen: false, skillItems: [], skillIndex: 0, skillQuery: '', skillHtml: null, skillDismissedFor: null,
    };
  `, view);

  // Typing / fetches skills for Claude Code session
  box.value = '/';
  listeners.input({ target: box });
  assert.equal(apiCalls.length, 1);
  assert.equal(apiCalls[0], '/api/sessions/s1/skills');

  apiQueue.shift().resolve({
    skills: [
      { name: 'alpha', description: 'First skill' },
      { name: 'beta', description: '日本語の説明' },
    ],
  });
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(pop.hidden, false);
  assert.equal(attrs.get('aria-expanded'), 'true');
  assert.equal(attrs.get('aria-activedescendant'), 'pc-skill-0');

  // ArrowDown during IME composition is ignored
  let prevented = false;
  listeners.keydown({ key: 'ArrowDown', isComposing: true, keyCode: 13, target: box, preventDefault() { prevented = true; } });
  assert.equal(prevented, false);
  assert.equal(attrs.get('aria-activedescendant'), 'pc-skill-0');

  listeners.keydown({ key: 'ArrowDown', isComposing: false, keyCode: 229, target: box, preventDefault() { prevented = true; } });
  assert.equal(prevented, false);
  assert.equal(attrs.get('aria-activedescendant'), 'pc-skill-0');

  // ArrowDown moves selection, Tab fills '/beta ' without sending
  listeners.keydown({ key: 'ArrowDown', isComposing: false, keyCode: 40, target: box, preventDefault() { prevented = true; } });
  assert.equal(prevented, true);
  assert.equal(attrs.get('aria-activedescendant'), 'pc-skill-1');

  focused = false;
  listeners.keydown({ key: 'Tab', shiftKey: false, ctrlKey: false, altKey: false, metaKey: false, isComposing: false, keyCode: 9, target: box, preventDefault() { prevented = true; } });
  assert.equal(box.value, '/beta ');
  assert.equal(sends, 0);
  assert.equal(focused, true);
  assert.equal(pop.hidden, true);
  assert.equal(attrs.get('aria-expanded'), 'false');

  // Escape dismisses list and redraw does not reopen it for the same value
  box.value = '/al';
  listeners.input({ target: box });
  assert.equal(pop.hidden, false);
  listeners.keydown({ key: 'Escape', isComposing: false, keyCode: 27, target: box, preventDefault() {}, stopPropagation() {} });
  assert.equal(pop.hidden, true);
  vm.runInContext('pcSkillSync({ fetch: false });', view);
  assert.equal(pop.hidden, true);

  // Restoring a draft starting with / opens the list without focusing
  focused = false;
  box.value = '/be';
  listeners.input({ target: box });
  assert.equal(pop.hidden, false);
  assert.equal(focused, false);

  // Empty list keeps the popover closed
  vm.runInContext('pcShell.skills = []; pcSkillSync({ fetch: false });', view);
  assert.equal(pop.hidden, true);

  // Regression: typing /a, pressing ArrowDown (index 1), then typing l (same filtered order, query changed -> index 0)
  // must update the DOM active state so highlighted item, aria-activedescendant, and Tab result all agree.
  const makeBtn = (name, i) => {
    const classes = new Set();
    const bAttrs = new Map();
    return {
      name,
      index: i,
      classList: { toggle: (c, on) => (on ? classes.add(c) : classes.delete(c)), contains: c => classes.has(c) },
      setAttribute: (k, v) => bAttrs.set(k, String(v)),
      getAttribute: k => bAttrs.get(k) ?? null,
      scrollIntoView() {},
    };
  };
  let renderedButtons = [];
  Object.defineProperty(pop, 'innerHTML', {
    get() { return this._html || ''; },
    set(val) {
      this._html = val;
      renderedButtons = [...val.matchAll(/data-pc-skill="([^"]+)"/g)].map((m, i) => {
        const b = makeBtn(m[1], i);
        const tag = val.slice(Math.max(0, m.index - 120), m.index + 80);
        if (tag.includes('is-active')) b.classList.toggle('is-active', true);
        b.setAttribute('aria-selected', tag.includes('aria-selected="true"') ? 'true' : 'false');
        return b;
      });
    },
    configurable: true,
  });
  pop.querySelectorAll = () => renderedButtons;

  vm.runInContext(`
    pcShell.skills = [
      { name: 'alpha', description: 'First' },
      { name: 'alpha-two', description: 'Second' },
    ];
    pcShell.skillHtml = null;
    pcShell.skillOpen = false;
  `, view);
  box.value = '/a';
  listeners.input({ target: box });
  assert.equal(attrs.get('aria-activedescendant'), 'pc-skill-0');
  assert.equal(renderedButtons[0].classList.contains('is-active'), true);
  assert.equal(renderedButtons[1].classList.contains('is-active'), false);

  listeners.keydown({ key: 'ArrowDown', isComposing: false, keyCode: 40, target: box, preventDefault() {} });
  assert.equal(attrs.get('aria-activedescendant'), 'pc-skill-1');
  assert.equal(renderedButtons[0].classList.contains('is-active'), false);
  assert.equal(renderedButtons[1].classList.contains('is-active'), true);

  box.value = '/al';
  listeners.input({ target: box });
  assert.equal(attrs.get('aria-activedescendant'), 'pc-skill-0');
  assert.equal(renderedButtons[0].classList.contains('is-active'), true);
  assert.equal(renderedButtons[0].getAttribute('aria-selected'), 'true');
  assert.equal(renderedButtons[1].classList.contains('is-active'), false);
  assert.equal(renderedButtons[1].getAttribute('aria-selected'), 'false');

  listeners.keydown({ key: 'Tab', shiftKey: false, ctrlKey: false, altKey: false, metaKey: false, isComposing: false, keyCode: 9, target: box, preventDefault() {} });
  assert.equal(box.value, '/alpha ');

  // Non-claude agent never fetches /skills
  apiCalls = [];
  vm.runInContext(`
    pcAvail.s.agent = 'codex';
    pcShell.skills = null;
    pcShell.skillsInFlight = false;
    pcSkillSync({ fetch: true });
  `, view);
  assert.equal(apiCalls.length, 0);
  assert.equal(pop.hidden, true);

  // Late response after session switch is dropped
  vm.runInContext(`
    pcAvail.s.agent = 'claude';
    pcShell.skills = null;
    pcShell.skillsInFlight = false;
    box_val = '/';
  `, view);
  box.value = '/';
  listeners.input({ target: box });
  assert.equal(apiCalls.length, 1);
  vm.runInContext(`
    pcShell = {
      key: 'b/s2', board: 'b', sessionId: 's2', draftKey: 'b/s2', name: 'たぬき',
      suggestion: '', suggestionReq: 0, suggestionInFlight: false,
      skills: null, skillsInFlight: false, skillsReq: 0, skillsFetchedAt: 0, skillsTalkLast: 0,
      skillOpen: false, skillItems: [], skillIndex: 0, skillQuery: '', skillHtml: null, skillDismissedFor: null,
    };
  `, view);
  apiQueue.shift().resolve({ skills: [{ name: 'stale', description: 'from s1' }] });
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(vm.runInContext('pcShell.skills', view), null);
  assert.equal(pop.hidden, true);
});

test('personaChatSkillMatchKind and personaChatSkillEnterTakes share the filter rule', () => {
  const c = loadPure();
  const review = { name: 'review', description: 'Review code changes' };
  const tidy = { name: 'tidy', description: 'Run compact cleanup' };
  const jp = { name: 'proofread', description: 'ドキュメントを校正する' };
  const ns = { name: 'plugin:skill', description: 'Namespaced helper' };

  assert.equal(c.personaChatSkillMatchKind(review, 'REV'), 'prefix');
  assert.equal(c.personaChatSkillMatchKind(review, 'view'), 'substring');
  assert.equal(c.personaChatSkillMatchKind(tidy, 'COMPACT'), 'description');
  assert.equal(c.personaChatSkillMatchKind(tidy, 'missing'), '');
  assert.equal(c.personaChatSkillMatchKind(review, ''), '');
  assert.equal(c.personaChatSkillMatchKind(ns, 'plugin:sk'), 'prefix');

  // Empty query takes the top entry
  assert.equal(c.personaChatSkillEnterTakes({ query: '', items: [review], activeIndex: 0, moved: false }), true);
  // Partial prefix takes the top entry
  assert.equal(c.personaChatSkillEnterTakes({ query: 'rev', items: [review], activeIndex: 0, moved: false }), true);
  // Exact full name (case-insensitive, namespaced) sends in one press when unmoved
  assert.equal(c.personaChatSkillEnterTakes({ query: 'review', items: [review], activeIndex: 0, moved: false }), false);
  assert.equal(c.personaChatSkillEnterTakes({ query: 'REVIEW', items: [review], activeIndex: 0, moved: false }), false);
  assert.equal(c.personaChatSkillEnterTakes({ query: 'plugin:skill', items: [ns], activeIndex: 0, moved: false }), false);
  // Moved highlight always takes the skill, even on full name or ASCII description match
  assert.equal(c.personaChatSkillEnterTakes({ query: 'review', items: [review], activeIndex: 0, moved: true }), true);
  assert.equal(c.personaChatSkillEnterTakes({ query: 'compact', items: [tidy], activeIndex: 0, moved: true }), true);
  // ASCII query matching only description sends in one press when unmoved
  assert.equal(c.personaChatSkillEnterTakes({ query: 'compact', items: [tidy], activeIndex: 0, moved: false }), false);
  assert.equal(c.personaChatSkillEnterTakes({ query: 'COMPACT', items: [tidy], activeIndex: 0, moved: false }), false);
  // Non-ASCII (Japanese) description match takes the highlighted skill
  assert.equal(c.personaChatSkillEnterTakes({ query: '校正', items: [jp], activeIndex: 0, moved: false }), true);
  // Empty list never takes
  assert.equal(c.personaChatSkillEnterTakes({ query: 'rev', items: [], activeIndex: 0, moved: false }), false);
});

test('persona-chat-view Enter handling with skill list open', async () => {
  const makeHarness = ({ coarse = false } = {}) => {
    const listeners = {};
    const attrs = new Map([['aria-expanded', 'false']]);
    let sends = [];
    let apiQueue = [];
    const box = {
      value: '',
      disabled: false,
      selectionStart: 0,
      selectionEnd: 0,
      isConnected: true,
      classList: { toggle() {} },
      getAttribute: k => attrs.get(k) ?? null,
      setAttribute: (k, v) => attrs.set(k, String(v)),
      removeAttribute: k => attrs.delete(k),
      matches: sel => sel === '.pc-input',
      focus() {},
      setSelectionRange(a, b) { this.selectionStart = a; this.selectionEnd = b; },
    };
    const pop = {
      hidden: true,
      innerHTML: '',
      scrollTop: 0,
      style: {},
      querySelectorAll: () => [],
      getBoundingClientRect: () => ({ top: 400, bottom: 500 }),
    };
    const foot = { getBoundingClientRect: () => ({ top: 420, bottom: 500 }) };
    const sendBtn = { disabled: false, title: '' };
    const el = {
      innerHTML: '',
      style: { paddingTop: '' },
      getBoundingClientRect: () => ({ top: 60, bottom: 500 }),
      querySelector: sel => {
        if (sel === '.pc-input') return box;
        if (sel === '.pc-skills') return pop;
        if (sel === '.pc-foot') return foot;
        if (sel === '[data-pc-send]') return sendBtn;
        if (sel === '.pc-status') return { isConnected: true, textContent: '' };
        if (sel === '.pc') return { dataset: { key: 'b/s1' }, getAttribute: () => '', setAttribute() {}, querySelector: q => (q === '.pc-input' ? box : null) };
        return null;
      },
      addEventListener(type, fn) { listeners[type] = fn; },
      querySelectorAll: () => [],
    };
    const store = new Map();
    const view = vm.createContext({
      CSS: { escape: s => s },
      enc: encodeURIComponent,
      document: { activeElement: null, hidden: false, addEventListener() {}, querySelector: () => null },
      window: {},
      matchMedia: q => ({ matches: coarse && q === '(pointer: coarse)', addEventListener() {} }),
      localStorage: { getItem: k => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) },
      isCoarsePointer: () => coarse,
      md: s => s,
      mdAutoLinks: s => s,
      pad2: n => String(n).padStart(2, '0'),
      personaName: p => p?.name || '',
      personaIconHtml: () => '',
      STATE_LABEL: {},
      TOKEN: '',
      prefs: { sessionChat: true },
      work: { doc: null, open: null },
      workTerm: { term: {}, board: 'b', sessionId: 's1', ended: null },
      workSending: false,
      workSendDrafts: new Map(),
      workSendBody: v => String(v ?? '').trim(),
      workAskEl: () => null,
      workSendWhy: () => '',
      restingState: () => 'done',
      sessionState: () => 'done',
      stateNow: () => ({}),
      wk: id => (id === 'wk-term-chat' ? el : null),
      api(url) {
        return new Promise(resolve => apiQueue.push({ url, resolve }));
      },
      workSendCore: async ({ box: b }) => { sends.push(b.value); return { went: true, entered: true }; },
      setTimeout,
      clearTimeout,
      note() {},
    });
    for (const file of ['util.js', 'persona.js', 'persona-chat.js', 'persona-chat-view.js']) {
      vm.runInContext(read(file), view, { filename: file });
    }
    const skills = [
      { name: 'review', description: 'Review the diff' },
      { name: 'review-all', description: 'Review everything' },
      { name: 'tidy', description: 'Run compact cleanup' },
      { name: 'proofread', description: 'ドキュメントを校正する' },
      { name: 'plugin:skill', description: 'Namespaced helper' },
    ];
    view.__skills = skills;
    vm.runInContext(`
      pcAvail = { key: 'b/s1', board: 'b', sessionId: 's1', s: { agent: 'claude', present: true, agentSession: { status: 'done' } }, name: 'きつね' };
      pcShell = {
        key: 'b/s1', board: 'b', sessionId: 's1', draftKey: 'b/s1', name: 'きつね',
        suggestion: '', suggestionReq: 0, suggestionInFlight: false,
        skills: __skills, skillsInFlight: false, skillsReq: 0, skillsFetchedAt: Date.now(), skillsTalkLast: 0,
        skillOpen: false, skillItems: [], skillIndex: 0, skillMoved: false, skillQuery: '', skillHtml: null, skillDismissedFor: null,
      };
    `, view);
    const type = v => { box.value = v; listeners.input({ target: box }); };
    const press = (key, extra = {}) => {
      let prevented = false;
      let stopped = false;
      listeners.keydown({
        key,
        isComposing: false,
        keyCode: key === 'Enter' ? 13 : key === 'ArrowDown' ? 40 : key === 'ArrowUp' ? 38 : key === 'Escape' ? 27 : 0,
        shiftKey: false,
        ctrlKey: false,
        altKey: false,
        metaKey: false,
        repeat: false,
        target: box,
        preventDefault() { prevented = true; },
        stopPropagation() { stopped = true; },
        ...extra,
      });
      return { prevented, stopped };
    };
    const flush = () => new Promise(resolve => setImmediate(resolve));
    return { view, box, pop, sends, apiQueue, type, press, flush };
  };

  // 1. Taken from top entry, then second Enter sends it
  {
    const h = makeHarness();
    h.type('/rev');
    assert.equal(h.pop.hidden, false);
    const r1 = h.press('Enter');
    assert.equal(r1.prevented, true);
    assert.equal(h.box.value, '/review ');
    assert.equal(h.pop.hidden, true);
    assert.deepEqual(h.sends, []);
    // Holding Enter down must not send right after accepting
    const rep = h.press('Enter', { repeat: true });
    assert.equal(rep.prevented, true);
    assert.deepEqual(h.sends, []);
    // Second deliberate Enter sends
    const r2 = h.press('Enter');
    assert.equal(r2.prevented, true);
    await h.flush();
    assert.deepEqual(h.sends, ['/review ']);
  }

  // 2. Taken after moving
  {
    const h = makeHarness();
    h.type('/rev');
    h.press('ArrowDown');
    const r = h.press('Enter');
    assert.equal(r.prevented, true);
    assert.equal(h.box.value, '/review-all ');
    assert.deepEqual(h.sends, []);
  }

  // 3. Full name sent in one press (unmoved), including namespaced skill
  {
    const h = makeHarness();
    h.type('/review');
    assert.equal(h.pop.hidden, false);
    const r = h.press('Enter');
    assert.equal(r.prevented, true);
    await h.flush();
    assert.deepEqual(h.sends, ['/review']);
    h.type('/plugin:skill');
    h.press('Enter');
    await h.flush();
    assert.deepEqual(h.sends, ['/review', '/plugin:skill']);
  }

  // 4. Full name typed, then moved -> takes the moved skill instead of sending
  {
    const h = makeHarness();
    h.type('/review');
    h.press('ArrowDown');
    const r = h.press('Enter');
    assert.equal(r.prevented, true);
    assert.equal(h.box.value, '/review-all ');
    assert.deepEqual(h.sends, []);
  }

  // 5. /compact with only a description match sends in one press when unmoved, takes when moved
  {
    const h = makeHarness();
    h.type('/compact');
    assert.equal(h.pop.hidden, false);
    const r = h.press('Enter');
    assert.equal(r.prevented, true);
    await h.flush();
    assert.deepEqual(h.sends, ['/compact']);

    h.type('/compact');
    h.press('ArrowDown');
    const r2 = h.press('Enter');
    assert.equal(r2.prevented, true);
    assert.equal(h.box.value, '/tidy ');
    assert.deepEqual(h.sends, ['/compact']);
  }

  // 6. Japanese search (description match) takes the highlighted skill
  {
    const h = makeHarness();
    h.type('/校正');
    assert.equal(h.pop.hidden, false);
    const r = h.press('Enter');
    assert.equal(r.prevented, true);
    assert.equal(h.box.value, '/proofread ');
    assert.deepEqual(h.sends, []);
  }

  // 7. IME composing Enter is ignored
  {
    const h = makeHarness();
    h.type('/rev');
    const r1 = h.press('Enter', { isComposing: true });
    assert.equal(r1.prevented, false);
    assert.equal(h.box.value, '/rev');
    assert.deepEqual(h.sends, []);
    const r2 = h.press('Enter', { keyCode: 229 });
    assert.equal(r2.prevented, false);
    assert.equal(h.box.value, '/rev');
    assert.deepEqual(h.sends, []);
  }

  // 8. Touch device (coarse pointer): Enter stays a newline even while the list is open
  {
    const h = makeHarness({ coarse: true });
    h.type('/rev');
    assert.equal(h.pop.hidden, false);
    const r = h.press('Enter');
    assert.equal(r.prevented, false);
    assert.equal(h.box.value, '/rev');
    assert.deepEqual(h.sends, []);
  }

  // 9. Shift+Enter and Alt+Enter stay as newlines
  {
    const h = makeHarness();
    h.type('/rev');
    const rShift = h.press('Enter', { shiftKey: true });
    assert.equal(rShift.prevented, false);
    const rAlt = h.press('Enter', { altKey: true });
    assert.equal(rAlt.prevented, false);
    assert.equal(h.box.value, '/rev');
    assert.deepEqual(h.sends, []);
  }

  // 10. List closed with Escape: Enter sends what was typed
  {
    const h = makeHarness();
    h.type('/rev');
    h.press('Escape');
    assert.equal(h.pop.hidden, true);
    const r = h.press('Enter');
    assert.equal(r.prevented, true);
    await h.flush();
    assert.deepEqual(h.sends, ['/rev']);
  }

  // 11. Text change forgets skillMoved; re-read keeps selection and skillMoved while the chosen skill remains
  {
    const h = makeHarness();
    h.type('/review');
    h.press('ArrowDown');
    assert.equal(vm.runInContext('pcShell.skillMoved', h.view), true);
    h.type('/review'); // unchanged text keeps skillMoved
    assert.equal(vm.runInContext('pcShell.skillMoved', h.view), true);
    h.type('/revie'); // changed text resets skillMoved
    assert.equal(vm.runInContext('pcShell.skillMoved', h.view), false);

    // Moved -> re-read with an added item and different order keeps the selected skill and accepts it on Enter
    h.type('/review');
    h.press('ArrowDown'); // selects 'review-all'
    assert.equal(vm.runInContext('pcShell.skillItems[pcShell.skillIndex].name', h.view), 'review-all');
    assert.equal(vm.runInContext('pcShell.skillMoved', h.view), true);
    vm.runInContext('pcSkillsFetch(true);', h.view);
    h.apiQueue.shift().resolve({
      skills: [
        { name: 'review-new', description: 'Added skill' },
        { name: 'review-all', description: 'Review everything' },
        { name: 'review', description: 'Review the diff' },
      ],
    });
    await h.flush();
    assert.equal(vm.runInContext('pcShell.skillMoved', h.view), true);
    assert.equal(vm.runInContext('pcShell.skillIndex', h.view), 1);
    assert.equal(vm.runInContext('pcShell.skillItems[pcShell.skillIndex].name', h.view), 'review-all');
    const rKeep = h.press('Enter');
    assert.equal(rKeep.prevented, true);
    assert.equal(h.box.value, '/review-all ');
    assert.deepEqual(h.sends, []);

    // Moved -> re-read where the selected skill disappears resets to index 0 and clears skillMoved
    h.type('/review');
    h.press('ArrowDown'); // selects 'review-all'
    assert.equal(vm.runInContext('pcShell.skillMoved', h.view), true);
    vm.runInContext('pcSkillsFetch(true);', h.view);
    h.apiQueue.shift().resolve({
      skills: [
        { name: 'review', description: 'Review the diff' },
        { name: 'review-other', description: 'Other review' },
      ],
    });
    await h.flush();
    assert.equal(vm.runInContext('pcShell.skillMoved', h.view), false);
    assert.equal(vm.runInContext('pcShell.skillIndex', h.view), 0);
    h.press('Enter');
    await h.flush();
    assert.deepEqual(h.sends, ['/review']);
  }

  // 12. Unmoved -> re-read stays at index 0 with skillMoved false
  {
    const h = makeHarness();
    h.type('/review');
    assert.equal(vm.runInContext('pcShell.skillMoved', h.view), false);
    assert.equal(vm.runInContext('pcShell.skillIndex', h.view), 0);
    vm.runInContext('pcSkillsFetch(true);', h.view);
    h.apiQueue.shift().resolve({
      skills: [
        { name: 'review-new', description: 'Added skill' },
        { name: 'review', description: 'Review the diff' },
      ],
    });
    await h.flush();
    assert.equal(vm.runInContext('pcShell.skillMoved', h.view), false);
    assert.equal(vm.runInContext('pcShell.skillIndex', h.view), 0);
  }
});
