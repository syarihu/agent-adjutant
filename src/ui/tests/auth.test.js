const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');

const coreSrc = fs.readFileSync(path.join(__dirname, '..', 'core.js'), 'utf8');

function extractFn(src, name) {
  const start = src.indexOf(`function ${name}(`);
  assert.ok(start >= 0, `missing ${name}`);
  let depth = 0;
  let i = src.indexOf('{', start);
  for (; i < src.length; i++) {
    if (src[i] === '{') depth++;
    else if (src[i] === '}') {
      depth--;
      if (depth === 0) return src.slice(start, i + 1);
    }
  }
  throw new Error(`unterminated ${name}`);
}

const ctx = { URLSearchParams };
vm.createContext(ctx);
vm.runInContext(extractFn(coreSrc, 'extractUrlToken'), ctx);
const extractUrlToken = loc => ({ ...ctx.extractUrlToken(loc) });

test('extracts #token= and leaves query intact', () => {
  assert.deepStrictEqual(
    extractUrlToken({ search: '?view=work', hash: '#token=abc123' }),
    { token: 'abc123', source: 'hash', remainingHash: '', cleanSearch: '?view=work' }
  );
});

test('extracts legacy ?token= and preserves deep-link hash', () => {
  assert.deepStrictEqual(
    extractUrlToken({ search: '?token=oldtok&view=agent', hash: '#task/t1' }),
    { token: 'oldtok', source: 'query', remainingHash: '#task/t1', cleanSearch: '?view=agent' }
  );
});

test('prefers #token= and strips any stale ?token= too', () => {
  assert.deepStrictEqual(
    extractUrlToken({ search: '?token=old&view=work', hash: '#token=new' }),
    { token: 'new', source: 'hash', remainingHash: '', cleanSearch: '?view=work' }
  );
});

test('leaves URLs without token untouched', () => {
  assert.deepStrictEqual(
    extractUrlToken({ search: '?view=todo', hash: '#gate/g1' }),
    { token: '', source: '', remainingHash: '#gate/g1', cleanSearch: '?view=todo' }
  );
});

test('extractUrlAppName strips #name= and ?name= and sanitizes the value', () => {
  const cleanCtx = { URLSearchParams };
  vm.createContext(cleanCtx);
  const cleanMatch = coreSrc.match(/^const cleanAppName = [\s\S]*?^};/m);
  assert.ok(cleanMatch, 'missing cleanAppName');
  vm.runInContext(`const MAX_APP_NAME_CHARS = 64;\n${cleanMatch[0]}\n${extractFn(coreSrc, 'extractUrlAppName')}`, cleanCtx);
  const extractUrlAppName = loc => ({ ...cleanCtx.extractUrlAppName(loc) });

  assert.deepStrictEqual(
    extractUrlAppName({ search: '?view=work', hash: '#name=adj%20Home%0A' }),
    { name: 'adj Home', source: 'hash', remainingHash: '', cleanSearch: '?view=work' }
  );
  assert.deepStrictEqual(
    extractUrlAppName({ search: '?name=adj%20Office&view=work', hash: '#task/t1' }),
    { name: 'adj Office', source: 'query', remainingHash: '#task/t1', cleanSearch: '?view=work' }
  );
  assert.deepStrictEqual(
    extractUrlAppName({ search: '?view=work', hash: '#task/t1' }),
    { name: '', source: '', remainingHash: '#task/t1', cleanSearch: '?view=work' }
  );
});

test('adoptUrlAppName marks URL names, replaces them on PC change, keeps phone/legacy names, and keeps PC name when URL omits name', () => {
  const fnMatch = coreSrc.match(/^const cleanAppName = [\s\S]*?^};/m);
  assert.ok(fnMatch, 'missing cleanAppName');
  const prefs = {};
  let savedCount = 0;
  let appliedCount = 0;
  const ctx2 = {
    prefs,
    document: { getElementById: () => null, activeElement: null },
    savePrefs: () => { savedCount++; },
    applyAppName: () => { appliedCount++; },
  };
  vm.createContext(ctx2);
  vm.runInContext(`const MAX_APP_NAME_CHARS = 64;\n${fnMatch[0]}\n${extractFn(coreSrc, 'adoptUrlAppName')}`, ctx2);

  // 1. Receive from PC -> sets appName and appNameSource = 'url'
  assert.strictEqual(ctx2.adoptUrlAppName('  adj Home\n  '), true);
  assert.strictEqual(prefs.appName, 'adj Home');
  assert.strictEqual(prefs.appNameSource, 'url');
  assert.strictEqual(savedCount, 1);
  assert.strictEqual(appliedCount, 1);

  // 2. PC changes name -> replaces URL-received name
  assert.strictEqual(ctx2.adoptUrlAppName('adj Office'), true);
  assert.strictEqual(prefs.appName, 'adj Office');
  assert.strictEqual(prefs.appNameSource, 'url');
  assert.strictEqual(savedCount, 2);
  assert.strictEqual(appliedCount, 2);

  // 3. Same URL name -> no-op
  assert.strictEqual(ctx2.adoptUrlAppName('adj Office'), false);
  assert.strictEqual(savedCount, 2);

  // 4. PC clears name (URL has no &name=) -> previously received name is kept
  assert.strictEqual(ctx2.adoptUrlAppName(''), false);
  assert.strictEqual(prefs.appName, 'adj Office');
  assert.strictEqual(prefs.appNameSource, 'url');
  assert.strictEqual(savedCount, 2);

  // 5. Phone-typed name (no appNameSource) -> protected
  prefs.appName = 'My Phone';
  delete prefs.appNameSource;
  assert.strictEqual(ctx2.adoptUrlAppName('adj Work'), false);
  assert.strictEqual(prefs.appName, 'My Phone');
  assert.strictEqual(prefs.appNameSource, undefined);

  // 6. Legacy saved name without marker -> protected
  prefs.appName = 'Legacy Mac';
  delete prefs.appNameSource;
  assert.strictEqual(ctx2.adoptUrlAppName('adj New'), false);
  assert.strictEqual(prefs.appName, 'Legacy Mac');

  // 7. Cleared on phone -> accepts PC name again
  delete prefs.appName;
  delete prefs.appNameSource;
  assert.strictEqual(ctx2.adoptUrlAppName('adj Fresh'), true);
  assert.strictEqual(prefs.appName, 'adj Fresh');
  assert.strictEqual(prefs.appNameSource, 'url');
});
