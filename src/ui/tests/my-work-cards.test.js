/* The groups of 「いまの仕事」 (its stylesheets, see my-work-sheets.js, and src/ui/tokens.css), run with `node --test`. A group, its heading or its body must
   not become a scroll container, or the repository heading stops sticking to the top of the list. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');

const strip = text => text.replace(/\/\*[\s\S]*?\*\//g, '');
const css = strip(require('./my-work-sheets.js'));
const tokens = strip(fs.readFileSync(path.join(__dirname, '..', 'tokens.css'), 'utf8'));

test('no rule of a .wk-group, .wk-head or .wk-body sets overflow, contain or transform', () => {
  const rules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter(m => /\.wk-(group|head|body)\b(?!-)/.test(m[1]));
  assert.ok(rules.length > 0, 'the group rules are found');
  for (const [, selector, body] of rules) {
    assert.doesNotMatch(body, /(^|[;\s])(overflow(-[xy])?|contain|transform)\s*:/, `${selector.trim()} must not set overflow, contain or transform`);
  }
});

test('the list column keeps the width the person set in 「いまの仕事」 at every width', () => {
  assert.doesNotMatch(css, /view-work\s+#list-resize\s*\{\s*display:\s*none/);
  assert.doesNotMatch(css, /view-work\s*\{\s*--list-w:\s*(240px|max\()/);
});

test('a row\'s title is not tinted by its state; the state is told by its icon and chip', () => {
  const rules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter(m => /\.wk-row\.(waiting|permission|done)\s+\.wk-title\b/.test(m[1]));
  for (const [, selector, body] of rules) {
    assert.doesNotMatch(body, /(^|[;\s])color\s*:\s*var\(--md-sys-color-(warning|error|success)\)/, `${selector.trim()} must not tint the title`);
  }
});

test('tokens.css defines every typescale, motion and state token the sheets of 「いまの仕事」 use', () => {
  const used = new Set(css.match(/var\(--md-sys-(typescale|motion|state)-[\w-]+/g)?.map(v => v.slice(4)));
  assert.ok(used.size > 0, 'the tokens are used');
  for (const name of used) assert.match(tokens, new RegExp(`${name}\\s*:`), `${name} is defined in tokens.css`);
});

test('the rule between rows is drawn under a plain row as well as under a wrapped one', () => {
  const rule = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].find(m => /::after/.test(m[1]) && /background:\s*var\(--wk-rule\)/.test(m[2]));
  assert.ok(rule, 'the divider rule is found');
  assert.match(rule[1], /\.wk-body\s*>\s*:is\(\.wk-row,\s*\.wk-band-row\)::after/, 'it covers a bare .wk-row and a .wk-band-row');
});

test('no selector nests :has() inside :has(), which CSS does not allow', () => {
  // Walk each selector's parentheses, remembering which open ones are a :has(.
  const nests = selector => {
    const open = [];
    for (let i = 0; i < selector.length; i++) {
      if (selector[i] === '(') {
        const has = selector.slice(Math.max(0, i - 4), i) === ':has';
        if (has && open.includes(true)) return true;
        open.push(has);
      } else if (selector[i] === ')') open.pop();
    }
    return false;
  };
  assert.ok(nests('.a:has(+ :is(.b, .c:has(> .d)))'), 'the check sees a nested :has()');
  for (const [, selector] of css.matchAll(/([^{}]+)\{[^{}]*\}/g)) assert.ok(!nests(selector), `${selector.trim()} nests :has()`);
});

const ruleOf = (selector, where = css) => [...where.matchAll(/([^{}]+)\{([^{}]*)\}/g)].find(m => m[1].trim() === selector)?.[2];

test('a row with things beside it is toned as one container, so its count, fold and buttons sit inside the tone', () => {
  const box = ':is(.wk-band-row:not(.ov-row-wrap), .wk-hubhead)';
  assert.ok(ruleOf(`${box}:hover`), 'hover tones the container');
  assert.match(ruleOf(`${box}:has(.wk-row[aria-current="true"])`) || '', /background:\s*var\(--md-sys-color-secondary-container\)/, 'selection tones the container');
  assert.match(ruleOf(`${box} .wk-row:is(:hover, :active, [aria-current="true"], [aria-current="true"]:hover)`) || '', /background:\s*transparent/, 'the row inside draws no tone of its own');
  // The hub's own wrapper inside a group's head stays clear, or the head would be toned twice.
  assert.ok([...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].some(m => /^\.wk-hubhead > \.wk-band-row/.test(m[1].trim()) && /background:\s*transparent/.test(m[2])));
});

test('what a hub runs is indented by a fixed amount, not by the text column a persona widens, and hangs on a tree line', () => {
  const kids = ruleOf('.wk-kids') || '';
  assert.match(kids, /margin-left:\s*24px/);
  assert.doesNotMatch(kids, /--wk-text-col/);
  const card = ruleOf('#wk-groups .wk-kids > :is(.wk-row, .wk-band-row)') || '';
  assert.match(card, /border:\s*1px solid var\(--wk-g-edge\)/, 'each child is a card with the glass edge');
  assert.match(card, /background:\s*var\(--wk-g-kid\)/, 'on the glass base a step lighter than the hub\'s');
  assert.ok(ruleOf('#wk-groups .wk-kids > :is(.wk-row, .wk-band-row)::before'), 'each child draws its piece of the tree line');
  assert.match(ruleOf('#wk-groups .wk-kids > :is(.wk-row, .wk-band-row)::after') || '', /content:\s*none/, 'a card has no rule between rows');
  assert.ok(ruleOf('#wk-groups .wk-kids > :is(.wk-row, .wk-band-row):last-child::before'), 'the last child ends the line');
  assert.match(ruleOf('#wk-groups .wk-kids > :is(.wk-row, .wk-band-row):first-child::before') || '', /top:\s*-9px/, 'the first child\'s stroke reaches up onto the hub card\'s border');
});

test('the hub that heads a group is a glass card with a gold line on its left edge, and selection tones it blue', () => {
  assert.match(ruleOf('.wk-hubhead') || '', /border:\s*1px solid var\(--wk-g-edge\)/);
  const hub = ruleOf('#wk-groups .wk-hubhead:not(:has(.wk-row[aria-current="true"]))') || '';
  assert.match(hub, /background:\s*var\(--wk-g-hub\)/);
  assert.match(hub, /box-shadow:\s*inset 2px 0 0 var\(--wk-g-gold\)/, 'the gold line is an inset shadow, so the layout does not move');
  assert.doesNotMatch(css, /--wk-hub-bg/, 'the warm fill is gone');
  const selected = ruleOf('#wk-groups .wk-hubhead:has(.wk-row[aria-current="true"])') || '';
  assert.match(selected, /background:\s*var\(--wk-g-sel\)/);
  assert.match(selected, /border-color:\s*var\(--wk-g-sel-edge\)/);
  const kid = ruleOf('#wk-groups .wk-kids > :is(.wk-row[aria-current="true"], .wk-band-row:has(.wk-row[aria-current="true"]))') || '';
  assert.match(kid, /background:\s*var\(--wk-g-sel\)/, 'a selected task card is the same blue');
  assert.match(kid, /border-color:\s*var\(--wk-g-sel-edge\)/);
  assert.match(ruleOf('.wk-hubhead .wk-count') || '', /color:\s*var\(--md-sys-color-on-surface-variant\)/);
  assert.match(ruleOf('.wk-hubhead:has(.wk-row[aria-current="true"]) .wk-count') || '', /color:\s*inherit/);
  assert.match(ruleOf('#wk-groups .wk-kids > :is(.wk-row:active, .wk-band-row:has(.wk-row:active))') || '', /transform:\s*none/, 'a pressed kid card does not scale, or its tree line would break');
  assert.match(ruleOf('#wk-groups .wk-kids > .wk-band-row .wk-row:active') || '', /transform:\s*none/);
  assert.match(ruleOf('#wk-groups .wk-hubhead:has(.wk-row[aria-current="true"]:active)') || '', /background:\s*color-mix\(in srgb, var\(--wk-g-ink\) calc\(var\(--wk-g-hover\) \* 2\), var\(--wk-g-sel\)\)/, 'a selected hub still shows the press, with the shrink off');
});

test('the glass colours follow the window opacity, with one value per theme and none for translucent or opaque alone', () => {
  const names = ['--wk-g-head', '--wk-g-hub', '--wk-g-kid', '--wk-g-ink', '--wk-g-edge', '--wk-g-gold', '--wk-g-sel', '--wk-g-sel-edge', '--wk-g-sub'];
  const light = ruleOf(':root') || '';
  assert.match(light, /--wk-glass:\s*calc\(1 - var\(--app-alpha, 1\)\)/, 'a browser, with no --app-alpha, reads as opaque');
  const dark = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter(m => /^:root(:where\(:not\(\[data-theme="light"\]\)\)|\[data-theme="dark"\])$/.test(m[1].trim())).map(m => m[2]);
  assert.strictEqual(dark.length, 2, 'the system dark theme and the chosen dark theme');
  for (const body of [light, ...dark]) {
    for (const name of names) assert.match(body, new RegExp(`${name}:\\s*rgb\\(`), `${name} is set`);
  }
  for (const body of [light, ...dark]) assert.match(body, /--wk-g-hover:\s*calc\(/, 'the hover is a share of the ink');
  // A hover or press tone that is a layer (background-image) does not fade: the cards' transition is on background-color.
  const toned = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter(m => m[1].includes('#wk-groups') && /var\(--wk-g-hover\)/.test(m[2]));
  assert.ok(toned.length >= 8, 'the hover and press rules are found');
  for (const [, selector, body] of toned) assert.doesNotMatch(body, /linear-gradient/, `${selector.trim()} mixes its tone into the colour`);
  for (const name of ['--wk-g-edge', '--wk-g-sub', '--wk-g-head']) {
    assert.match(light, new RegExp(`${name}:[^;]*var\\(--wk-glass\\)`), `${name} gains contrast as the window clears`);
  }
});

test('a parent issue\'s heading is the same glass as a hub card, and blue when selected', () => {
  assert.match(ruleOf('#wk-groups .wk-head.parent') || '', /background:\s*var\(--wk-g-hub\)/);
  assert.match(ruleOf('#wk-groups .wk-head.parent') || '', /box-shadow:\s*inset 0 0 0 1px var\(--wk-g-edge\)/, 'its edge is a ring, so no border width is added');
  const selected = ruleOf('#wk-groups .wk-head.parent:has(> .wk-head-main[aria-current="true"])') || '';
  assert.match(selected, /background:\s*var\(--wk-g-sel\)/);
  assert.match(selected, /box-shadow:\s*inset 0 0 0 1px var\(--wk-g-sel-edge\)/);
  assert.match(ruleOf('#wk-groups .wk-head.parent:has(> button.wk-head-main):hover') || '', /background:\s*color-mix\(in srgb, var\(--wk-g-ink\) var\(--wk-g-hover\), var\(--wk-g-hub\)\)/);
  assert.match(ruleOf('#wk-groups .wk-head.parent:has(> .wk-head-main[aria-current="true"]):hover') || '', /background:\s*color-mix\(in srgb, var\(--wk-g-ink\) var\(--wk-g-hover\), var\(--wk-g-sel\)\)/);
  assert.match(ruleOf('#wk-groups .wk-head.parent .wk-head-sub') || '', /color:\s*var\(--wk-g-sub\)/);
  assert.match(ruleOf('#wk-groups .wk-head.parent:has(> .wk-head-main[aria-current="true"]) .wk-head-sub') || '', /color:\s*inherit/);
  assert.match(ruleOf('#wk-groups .wk-head:not(.repo, .parent)') || '', /background:\s*transparent/);
});

test('in the app, the repository heading lets the window through as the board\'s heads do', () => {
  const shell = strip(fs.readFileSync(path.join(__dirname, '..', 'app-shell.css'), 'utf8'));
  const head = '#wk-groups > .wk-group > .wk-head.repo';
  assert.match(ruleOf(`[data-shell="app"] ${head}`, shell) || '', /var\(--app-head-fill\)/);
  const material = ruleOf(`[data-shell="app"][data-app-background="material"] ${head}`, shell) || '';
  assert.match(material, /var\(--app-solid\)/);
  assert.match(material, /backdrop-filter:\s*var\(--app-blur\)/);
});

test('the count of a hub that heads a group is as wide as the fold that takes its place on hover', () => {
  const count = ruleOf('.wk-hubhead .wk-count') || '';
  const fold = ruleOf('.wk-fold') || '';
  const width = fold.match(/(?:^|[;\s])width:\s*(\d+px)/)?.[1];
  assert.ok(width, 'the fold has a width');
  assert.match(count, new RegExp(`min-width:\\s*${width}`));
});

test('a row\'s state chip stays on one line and is cut with an ellipsis', () => {
  const chip = ruleOf('.wk-gate, .wk-line.ask') || '';
  assert.match(chip, /white-space:\s*nowrap/);
  assert.match(chip, /text-overflow:\s*ellipsis/);
  assert.match(chip, /overflow:\s*hidden/);
  assert.match(chip, /max-width:\s*100%/);
  // text-overflow does not cut the text of a flex box.
  assert.doesNotMatch(chip, /display:\s*inline-flex/);
});

test('reduced motion stills a row container with a selector as specific as the one that animates it', () => {
  const box = ':is(.wk-band-row:not(.ov-row-wrap), .wk-hubhead)';
  const reduced = css.match(/@media \(prefers-reduced-motion: reduce\) \{([\s\S]*?\n)\}/g)?.join('\n') || '';
  const rules = [...reduced.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(m => [m[1].split(',').map(x => x.trim()), m[2]]);
  // A selector is split on its commas, so the container's :is( list comes back joined.
  const has = (sel, prop) => rules.some(([sels, body]) => sels.join(', ').includes(sel) && new RegExp(`${prop}:\\s*none`).test(body));
  assert.ok(has(box, 'transition'), 'the container transition is turned off');
  assert.ok(has(`${box}:has(.wk-row:active)`, 'transform'), 'the container press does not scale');
});

test('the count of a selected hub head takes the selection tone\'s text colour', () => {
  assert.match(ruleOf('.wk-hubhead:has(.wk-row[aria-current="true"]) .wk-count') || '', /color:\s*inherit/);
});

test('the red dot of an unread row sits at its card\'s corner, takes no room from the text and sits under it', () => {
  const rules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)];
  const anchors = rules.filter(m => m[1].includes(':has(.wk-row > .todo-unseen)') || m[1].includes('.wk-row:has(> .todo-unseen)'));
  assert.ok(anchors.length > 0, 'the anchor rules are found');
  for (const [, selector, body] of anchors) {
    assert.doesNotMatch(body, /(^|[;\s])padding(-[a-z-]+)?\s*:/, `${selector.trim()} must not pad the row for the dot`);
  }
  // The card is the dot's anchor and stacking context: the band row, and the group's head for a hub's row inside it (its band row is not).
  const card = ':is(.wk-hubhead, .wk-band-row:not(.ov-row-wrap, .wk-hubhead > .wk-band-row)):has(.wk-row > .todo-unseen)';
  assert.match(ruleOf(card) || '', /position:\s*relative;\s*isolation:\s*isolate/, 'the card is the dot\'s anchor and stacking context');
  // The row inside a card is neither, or the dot would anchor to the row again.
  assert.match(ruleOf(':is(.wk-hubhead, .wk-band-row:not(.ov-row-wrap)) .wk-row:has(> .todo-unseen)') || '', /position:\s*static;\s*isolation:\s*auto/, 'the row in a card is not the anchor');
  assert.match(ruleOf(':is(.wk-hubhead, .wk-band-row:not(.ov-row-wrap)) .wk-row > .todo-unseen') || '', /top:\s*6px;\s*right:\s*6px/, 'the dot is at the card\'s corner, inside its curve');
  assert.match(ruleOf('.wk-row > .todo-unseen') || '', /z-index:\s*-1/, 'the dot is in the lowest layer of the card');
});

test('a working or restarting hub keeps its mark still and turns a ring round it, still drawn with reduced motion', () => {
  const rings = [
    ['row mark', st => `.wk-row > .wk-glyph.hubicon.${st}::after`],
    ['hub chip', () => '.wk-hub.working .wk-hub-mark::after'],
  ];
  const rules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(m => [m[1].split(',').map(x => x.trim()), m[2]]);
  const reduced = [...(css.match(/@media \(prefers-reduced-motion: reduce\) \{([\s\S]*?\n)?\}/g) || []).join('\n').matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(m => [m[1].split(',').map(x => x.trim()), m[2]]);
  const find = (where, sel) => where.filter(([sels]) => sels.includes(sel)).map(([, body]) => body);
  for (const [name, sel] of rings) {
    for (const st of ['working', 'restarting']) {
      const s = sel(st);
      assert.ok(find(rules, s).some(b => /animation:\s*wk-spin 1\.1s linear infinite/.test(b) && /border-right-color:\s*transparent/.test(b)), `${name} (${st}) turns a ring`);
      assert.ok(find(reduced, s).some(b => /animation:\s*none/.test(b)), `${name} (${st}) stands still with reduced motion`);
    }
  }
  assert.match(ruleOf('.wk-glyph.hubicon') || '', /animation:\s*none/, 'the hub mark itself stays still');
  assert.match(ruleOf('.wk-hub.working .wk-hub-mark') || '', /position:\s*relative/, 'the chip mark anchors its ring');
  const rowMark = ruleOf('.wk-row > .wk-glyph.hubicon.working, .wk-row > .wk-glyph.hubicon.restarting') || '';
  assert.match(rowMark, /position:\s*relative/, 'the row mark anchors its ring');
  // `.wk-glyph.working` turns every glyph and comes later than `.wk-glyph.hubicon`, so the working hub's mark must be stilled by a more specific rule.
  assert.match(rowMark, /animation:\s*none/, 'a working hub\'s row mark stays still');
  assert.doesNotMatch(css, /\.wk-row \.wk-glyph\.hubicon[^{]*::after/, 'the row ring does not reach the badge');
  assert.doesNotMatch(css, /\.wk-ava \.wk-glyph\.hubicon/, 'persona badge no longer uses hubicon ring rules');
  const personaCss = fs.readFileSync(path.join(__dirname, '..', 'persona.css'), 'utf8');
  assert.doesNotMatch(personaCss, /\.wk-ava-crown/, 'crown styles are removed');
  assert.doesNotMatch(personaCss, /\.wk-ava \.wk-glyph\.hubicon/, 'hubicon persona badge overrides are removed');
});
