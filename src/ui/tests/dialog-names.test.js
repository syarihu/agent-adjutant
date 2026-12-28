/* Every dialog written in page-body.html has an accessible name, and what it points at for the name and the description is there,
   run with `node --test`. #question-dialog is the one exception: dialog-stack.js names it after the heading of the layer on top. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');

const body = fs.readFileSync(path.join(__dirname, '..', 'page-body.html'), 'utf8');
const dialogs = [...body.matchAll(/<dialog\b[^>]*>/g)].map(m => {
  const tag = m[0];
  const attr = name => (tag.match(new RegExp(`\\s${name}="([^"]*)"`)) || [])[1];
  return { tag, id: attr('id'), label: attr('aria-label'), labelledby: attr('aria-labelledby'), describedby: attr('aria-describedby') };
});
const idCount = id => (body.match(new RegExp(`\\sid="${id}"`, 'g')) || []).length;
// The opening tag of the element that carries the id.
const tagOf = id => {
  const at = body.indexOf(` id="${id}"`);
  return body.slice(body.lastIndexOf('<', at), body.indexOf('>', at) + 1);
};

test('every dialog in the page has a name, from its own heading or a label', () => {
  assert.ok(dialogs.length > 10, 'the dialogs were not found in page-body.html');
  for (const d of dialogs) {
    if (d.id === 'question-dialog') continue;
    assert.ok(d.label || d.labelledby, `${d.tag} has no accessible name`);
  }
  const script = fs.readFileSync(path.join(__dirname, '..', 'dialog-stack.js'), 'utf8');
  assert.match(script, /dlg\(\)\.setAttribute\('aria-labelledby', h\.id\)/, 'the question dialog is no longer named by its script');
});

test('what a dialog is named and described by is one element in the page, and not hidden text', () => {
  for (const d of dialogs) {
    for (const ref of [d.labelledby, d.describedby].filter(Boolean).flatMap(v => v.split(/\s+/))) {
      assert.strictEqual(idCount(ref), 1, `${d.id} points at #${ref}, which is not exactly one element`);
      // A hidden element is still read out when it is pointed at, so it may only be one that is empty until a script fills it.
      const tag = tagOf(ref);
      const after = body.slice(body.indexOf(tag) + tag.length);
      assert.ok(!/\shidden[\s>]/.test(tag) || after.startsWith('</'), `${d.id} points at #${ref}, which is hidden with text in it`);
    }
  }
});

test('the dialogs that ask before stopping or removing something are described by what they warn about', () => {
  const described = Object.fromEntries(dialogs.map(d => [d.id, d.describedby]));
  assert.deepStrictEqual(
    ['hub-stop-dialog', 'close-dialog', 'reader-close-dialog', 'sess-restart-dialog', 'move-agent-dialog', 'cleanup-dialog', 'emulator-stop-dialog', 'watch-remove-dialog']
      .map(id => [id, described[id]]),
    [['hub-stop-dialog', 'hub-stop-lead hub-stop-warnings'], ['close-dialog', 'close-text'], ['reader-close-dialog', 'reader-close-text'],
      ['sess-restart-dialog', 'sess-restart-lead sess-restart-warnings'],
      ['move-agent-dialog', 'move-agent-text move-agent-warnings'], ['cleanup-dialog', 'cleanup-text'],
      ['emulator-stop-dialog', 'emulator-stop-text'], ['watch-remove-dialog', 'watch-remove-lines']]);
});
