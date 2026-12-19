/* The pure polling pace rules (src/ui/poll-pace.js), run with `node --test`. Loaded into one
   context the way the browser shares its global scope, as my-work-away.test.js does. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const ctx = vm.createContext({});
vm.runInContext(fs.readFileSync(path.join(__dirname, '..', 'poll-pace.js'), 'utf8'), ctx, { filename: 'poll-pace.js' });
const plain = x => JSON.parse(JSON.stringify(x));
const { pollFastRuns, pollSlowReads } = ctx;
// `const`s of a script are in its context's scope, not on its global object.
const { POLL_FAST_MS, POLL_SLOW_MS } = vm.runInContext('({ POLL_FAST_MS, POLL_SLOW_MS })', ctx);

test('poll intervals match the fast and slow timers and stay within the server freshness window', () => {
  assert.equal(POLL_FAST_MS, 2000);
  assert.equal(POLL_SLOW_MS, 10000);
  assert.ok(POLL_SLOW_MS < 90000);
});

test('fast tick runs only while the page is shown', () => {
  assert.equal(pollFastRuns(false), true);
  assert.equal(pollFastRuns(true), false);
});

test('shown slow tick matches the previous behaviour for work and other views', () => {
  for (const multiBoard of [true, false]) {
    assert.deepEqual(plain(pollSlowReads(false, 'work', multiBoard)), {
      boards: true,
      others: false,
      work: false,
      state: false,
    });
    for (const view of ['board', 'todo']) {
      assert.deepEqual(plain(pollSlowReads(false, view, multiBoard)), {
        boards: true,
        others: true,
        work: true,
        state: false,
      });
    }
  }
});

test('hidden slow tick reads boards, others and work for every view', () => {
  for (const view of ['work', 'board', 'todo']) {
    for (const multiBoard of [true, false]) {
      const reads = plain(pollSlowReads(true, view, multiBoard));
      assert.equal(reads.boards, true);
      assert.equal(reads.others, true);
      assert.equal(reads.work, true);
    }
  }
});

test('slow tick reads state only when hidden and serving a single board', () => {
  for (const view of ['work', 'board', 'todo']) {
    assert.equal(pollSlowReads(true, view, false).state, true);
    assert.equal(pollSlowReads(true, view, true).state, false);
    assert.equal(pollSlowReads(false, view, false).state, false);
    assert.equal(pollSlowReads(false, view, true).state, false);
  }
});
