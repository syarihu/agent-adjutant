/* The rate-limit rows under the list column (workRateHtml in src/ui/my-work.js), run with `node --test`.
   my-work.js draws into the page as it loads, so only the pure rate helpers are cut out and run alongside util.js. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = name => fs.readFileSync(path.join(__dirname, '..', name), 'utf8');
const myWork = read('my-work.js');
const cut = re => {
  const m = myWork.match(re);
  assert.ok(m, `not found: ${re}`);
  return m[0];
};

const ctx = vm.createContext({});
vm.runInContext(read('util.js'), ctx, { filename: 'util.js' });
vm.runInContext([
  cut(/^const workPercent = [^\n]*;/m),
  cut(/^function workRateResetAt[\s\S]*?^}/m),
  cut(/^const RATE_POOLS = [^\n]*;/m),
  cut(/^function workRateHtml[\s\S]*?^}/m),
].join('\n'), ctx, { filename: 'my-work.js' });
const { workRateHtml } = ctx;

/* Epoch seconds for a local wall-clock time, so assertions hold in any time zone. */
const localSecs = (y, m, d, h, min, s = 0) => Math.floor(new Date(y, m - 1, d, h, min, s).getTime() / 1000);

/* Extract each `.wk-rate-win` span's title and visible text (with tags stripped). */
const windowsOf = html => [...html.matchAll(/<span class="wk-rate-win" title="([^"]*)">([\s\S]*?)<\/span>(?=<span class="wk-rate-win"|<\/div>)/g)]
  .map(([, title, body]) => ({ title, text: body.replace(/<[^>]+>/g, '') }));

test('five-hour window shows time only and seven-day window shows date and time, with countdowns kept in tooltips', () => {
  const now = localSecs(2026, 12, 7, 2, 59);
  const fiveReset = localSecs(2026, 12, 7, 4, 59);
  const sevenReset = localSecs(2026, 12, 9, 19, 26);
  const html = workRateHtml({
    accounts: [{
      agent: 'claude',
      configDir: '/home/u/.claude',
      lastEventAt: now - 120,
      fiveHour: { usedPercent: 17, resetsAt: fiveReset },
      sevenDay: { usedPercent: 8, resetsAt: sevenReset },
    }],
  }, now);

  const wins = windowsOf(html);
  assert.strictEqual(wins.length, 2);
  assert.strictEqual(wins[0].text, '5時間17% · 4:59');
  assert.strictEqual(wins[0].title, '5時間: 17% 使用 · あと2時間でリセット');
  assert.strictEqual(wins[1].text, '7日8% · 12/9 19:26');
  assert.strictEqual(wins[1].title, '7日: 8% 使用 · あと2日でリセット');
  assert.ok(!wins[0].text.includes('リセット') && !wins[1].text.includes('リセット'));
});

test('minutes are zero-padded and hours are not, including across midnight on the five-hour window', () => {
  const now = localSecs(2026, 12, 7, 23, 0);
  const fiveReset = localSecs(2026, 12, 8, 0, 5);
  const sevenReset = localSecs(2026, 12, 14, 3, 7);
  const html = workRateHtml({
    accounts: [{
      agent: 'claude',
      configDir: '/home/u/.claude',
      lastEventAt: now,
      fiveHour: { usedPercent: 42, resetsAt: fiveReset },
      sevenDay: { usedPercent: 12, resetsAt: sevenReset },
    }],
  }, now);

  const wins = windowsOf(html);
  assert.strictEqual(wins[0].text, '5時間42% · 0:05');
  assert.strictEqual(wins[0].title, '5時間: 42% 使用 · あと1時間でリセット');
  assert.strictEqual(wins[1].text, '7日12% · 12/14 3:07');
  assert.strictEqual(wins[1].title, '7日: 12% 使用 · あと6日でリセット');
});

test('a window whose reset time has passed shows 更新待ち in both the row and tooltip', () => {
  const now = localSecs(2026, 12, 7, 5, 0);
  const html = workRateHtml({
    accounts: [{
      agent: 'claude',
      configDir: '/home/u/.claude',
      lastEventAt: now,
      fiveHour: { usedPercent: 95, resetsAt: now },
      sevenDay: { usedPercent: 75, resetsAt: now - 60 },
    }],
  }, now);

  const wins = windowsOf(html);
  assert.strictEqual(wins[0].text, '5時間95% · 更新待ち');
  assert.strictEqual(wins[0].title, '5時間: 95% 使用 · 更新待ち');
  assert.strictEqual(wins[1].text, '7日75% · 更新待ち');
  assert.strictEqual(wins[1].title, '7日: 75% 使用 · 更新待ち');
  assert.ok(html.includes('wk-ctx crit'));
  assert.ok(html.includes('wk-ctx warn'));
});

test('missing or unusable resetsAt and missing now omit the reset part without rendering NaN', () => {
  const now = localSecs(2026, 12, 7, 3, 0);
  const noReset = workRateHtml({
    accounts: [{
      agent: 'claude',
      configDir: '/home/u/.claude',
      fiveHour: { usedPercent: 10 },
      sevenDay: { usedPercent: 20, resetsAt: 1e20 },
    }],
  }, now);
  const wins = windowsOf(noReset);
  assert.strictEqual(wins[0].text, '5時間10%');
  assert.strictEqual(wins[0].title, '5時間: 10% 使用');
  assert.strictEqual(wins[1].text, '7日20%');
  assert.strictEqual(wins[1].title, '7日: 20% 使用');
  assert.ok(!noReset.includes('NaN'), noReset);

  const noNow = workRateHtml({
    accounts: [{
      agent: 'claude',
      configDir: '/home/u/.claude',
      fiveHour: { usedPercent: 10, resetsAt: now + 3600 },
    }],
  }, null);
  assert.strictEqual(windowsOf(noNow)[0].text, '5時間10%');
  assert.strictEqual(windowsOf(noNow)[0].title, '5時間: 10% 使用');
});

test('multiple accounts include the config directory basename and errors render alongside accounts', () => {
  const now = localSecs(2026, 12, 7, 3, 0);
  const html = workRateHtml({
    accounts: [
      { agent: 'claude', configDir: '/home/u/.claude-work', fiveHour: { usedPercent: 5, resetsAt: now + 3600 } },
      { agent: 'claude', configDir: '/home/u/.claude-oss', fiveHour: { usedPercent: 15, resetsAt: now + 7200 } },
    ],
    error: 'boom <script>',
  }, now);
  assert.ok(html.includes('<b>claude · .claude-work</b>'), html);
  assert.ok(html.includes('<b>claude · .claude-oss</b>'), html);
  assert.ok(html.includes('<div class="wk-rate-err">レート制限を読めません: boom &lt;script&gt;</div>'), html);
});

test('agy pools are lines of their own after Claude, and an account directory is named only when its agent has more than one', () => {
  const now = localSecs(2026, 12, 7, 2, 0);
  const win = used => ({ usedPercent: used, resetsAt: localSecs(2026, 12, 7, 4, 0) });
  const names = accounts => [...workRateHtml({ accounts }, now).matchAll(/<b>([^<]*)<\/b>/g)].map(m => m[1]);
  const claude = { agent: 'claude', configDir: '/home/u/.claude', lastEventAt: now, fiveHour: win(10) };
  const gemini = { agent: 'agy', configDir: '/home/u/.gemini/config', pool: 'gemini', lastEventAt: now, fiveHour: win(92) };
  const third = { ...gemini, pool: 'thirdParty', fiveHour: win(12) };

  assert.deepStrictEqual(names([claude, gemini, third]), ['claude', 'agy · Gemini', 'agy · 他社モデル']);
  assert.deepStrictEqual(
    names([claude, { ...claude, configDir: '/home/u/.claude-work' }, gemini]),
    ['claude · .claude', 'claude · .claude-work', 'agy · Gemini'],
  );
  // A pool this page does not know is shown by its key.
  assert.deepStrictEqual(names([{ ...gemini, pool: 'other' }]), ['agy · other']);
});

test('a codex account with only a seven-day window is one line named by its agent, with no pool', () => {
  const now = localSecs(2026, 12, 7, 2, 59);
  const html = workRateHtml({
    accounts: [{
      agent: 'codex',
      configDir: '/home/u/.codex',
      lastEventAt: now - 60,
      sevenDay: { usedPercent: 13, resetsAt: localSecs(2026, 12, 9, 19, 26) },
    }],
  }, now);

  assert.strictEqual(html.match(/<div class="wk-rate-acct"/g).length, 1);
  assert.match(html, /<b>codex<\/b>/);
  const wins = windowsOf(html);
  assert.strictEqual(wins.length, 1);
  assert.strictEqual(wins[0].text, '7日13% · 12/9 19:26');
});

test('an account name is a line of its own and both of its windows share the line under it', () => {
  const now = localSecs(2026, 12, 7, 2, 0);
  const win = used => ({ usedPercent: used, resetsAt: localSecs(2026, 12, 7, 4, 0) });
  const html = workRateHtml({
    accounts: [
      { agent: 'claude', configDir: '/home/u/.claude', lastEventAt: now - 120, fiveHour: win(31), sevenDay: win(44) },
      { agent: 'agy', configDir: '/home/u/.gemini/config', pool: 'gemini', fiveHour: win(92) },
      { agent: 'agy', configDir: '/home/u/.gemini/config', pool: 'thirdParty', fiveHour: win(12) },
    ],
  }, now);

  const accts = [...html.matchAll(/<div class="wk-rate-acct" title="([^"]*)"><b>([^<]*)<\/b><div class="wk-rate-wins">([\s\S]*?)<\/div><\/div>/g)]
    .map(([, title, name, wins]) => ({ title, name, wins: (wins.match(/class="wk-rate-win"/g) || []).length }));
  assert.deepStrictEqual(accts, [
    { title: '最後に聞いたのは2分前', name: 'claude', wins: 2 },
    { title: '', name: 'agy · Gemini', wins: 1 },
    { title: '', name: 'agy · 他社モデル', wins: 1 },
  ]);
});

test('an account with no usable window is left out', () => {
  const html = workRateHtml({
    accounts: [{ agent: 'claude', configDir: '/home/u/.claude', fiveHour: { usedPercent: null } }],
  }, localSecs(2026, 12, 7, 2, 0));
  assert.strictEqual(html, '');
});
