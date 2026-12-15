/* The display dialog's persona switch (drawPersonasSetting, changePersonasSetting in src/ui/actions.js), run with `node --test`:
   a change that is still out and a dialog opened again. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const src = fs.readFileSync(path.join(__dirname, '..', 'actions.js'), 'utf8');
const cut = re => { const m = src.match(re); assert.ok(m, `not found: ${re}`); return m[0]; };

function world() {
  const els = { 'display-personas': { checked: false, disabled: true }, 'display-personas-error': { hidden: true, textContent: '' } };
  const calls = [];
  const gates = [];
  const ctx = vm.createContext({
    parkEl: id => els[id], refreshWork() {},
    boardApi: (base, p, o) => new Promise(resolve => { calls.push([p, o?.method || 'GET']); gates.push(resolve); }),
  });
  vm.runInContext([cut(/^let personasAsk = 0;/m), cut(/^let personasPost = null;/m), cut(/^async function drawPersonasSetting[\s\S]*?^}/m), cut(/^function changePersonasSetting[\s\S]*?^}/m)].join('\n'), ctx);
  return { els, calls, gates, ctx };
}
const tick = () => new Promise(r => setImmediate(r));

test('a dialog opened while a change is out reads the switch after the change has landed, and shows what the server says then', async () => {
  const w = world();
  w.els['display-personas'].checked = true; // the person just ticked it
  const post = vm.runInContext('changePersonasSetting(parkEl("display-personas"))', w.ctx);
  await tick();
  assert.deepStrictEqual(w.calls, [['/api/personas', 'POST']]);
  // Reopened at once: the read starts at once but does not go out yet.
  const read = vm.runInContext('drawPersonasSetting()', w.ctx);
  await tick();
  assert.deepStrictEqual(w.calls, [['/api/personas', 'POST']]);
  assert.strictEqual(w.els['display-personas'].disabled, true);
  // The change lands (its own result is overtaken by the read and not applied), then the read goes out and wins.
  w.gates[0]({ enabled: true });
  await post;
  await tick();
  assert.deepStrictEqual(w.calls, [['/api/personas', 'POST'], ['/api/personas', 'GET']]);
  w.gates[1]({ enabled: true });
  await read;
  assert.strictEqual(w.els['display-personas'].checked, true);
  assert.strictEqual(w.els['display-personas'].disabled, false);
});

test('a change that is the latest action applies its own result', async () => {
  const w = world();
  w.els['display-personas'].checked = true;
  const post = vm.runInContext('changePersonasSetting(parkEl("display-personas"))', w.ctx);
  await tick();
  w.gates[0]({ enabled: false, error: 'the folder cannot be read' });
  await post;
  assert.strictEqual(w.els['display-personas'].checked, false);
  assert.strictEqual(w.els['display-personas'].disabled, false);
  assert.strictEqual(w.els['display-personas-error'].textContent, 'the folder cannot be read');
});
