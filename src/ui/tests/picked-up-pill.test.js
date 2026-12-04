/* The card of a task the watch took up on its own says 拾った; an ordinary task's card does not.
   Run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const src = fs.readFileSync(path.join(__dirname, '..', 'cards.js'), 'utf8');
const m = src.match(/^function pickedUpPillHtml\(task\) \{[\s\S]*?\n\}\n/m);
assert.ok(m, 'not found: pickedUpPillHtml');
const ctx = vm.createContext({});
vm.runInContext(m[0], ctx, { filename: 'cards.js' });
const pickedUpPillHtml = vm.runInContext('pickedUpPillHtml', ctx);

test('a picked-up task gets the pill, and only its presence is read', () => {
  const html = pickedUpPillHtml({ pickedUp: { issueUpdatedAt: '<img onerror=x>' } });
  assert.ok(html.includes('拾った') && html.includes('m3-pill'));
  assert.ok(html.includes('見張りが自分で拾ったタスク。PR はドラフトのままで、マージは人が決める'));
  assert.ok(!html.includes('<img') && !html.includes('onerror'));
});

test('any other task gets none', () => {
  for (const task of [{}, { pickedUp: null }, { pickedUp: undefined }]) assert.equal(pickedUpPillHtml(task), '');
});
