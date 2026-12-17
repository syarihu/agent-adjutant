/* ── Persona: the name and icon adjutant gave a session while persona mode is on ──────────────────────
   The server sends `persona {key, name, nameEn, icon}` on a row, a task card, a hub and an inbox item, and nothing while the mode is off. A built-in icon is
   a shape and a colour, drawn here as inline SVG with no face and no letters, so it reads as a mark and not as a person. A custom one is an image
   of the person's own folder, `{url}` under /api/personas/icon/, which the board serves only for a file of its pool; the url is checked
   for that prefix before it goes into an `<img>`. The icon is decoration (`aria-hidden`): the name beside it is the text. It is a label
   adjutant picked, not a GitHub user, and the tooltip says so. Everything that came from the server goes through `esc`. */
const PERSONA_TIP = 'adjutant が付けた呼び名です（GitHub のユーザーではありません）';
const PERSONA_ICON_PREFIX = '/api/personas/icon/';
const PERSONA_COLORS = {
  red: '#e5484d', orange: '#f76b15', yellow: '#f5c400', green: '#30a46c', teal: '#12a594',
  blue: '#3e63dd', indigo: '#6e56cf', purple: '#ab4aba', pink: '#d6409f', brown: '#a18072',
};
const PERSONA_SHAPES = {
  circle: '<circle cx="8" cy="8" r="7"/>',
  triangle: '<polygon points="8,1.5 15,14 1,14"/>',
  square: '<rect x="2" y="2" width="12" height="12" rx="1.5"/>',
  diamond: '<polygon points="8,1 15,8 8,15 1,8"/>',
  hexagon: '<polygon points="8,1 14.5,4.5 14.5,11.5 8,15 1.5,11.5 1.5,4.5"/>',
};

/* Whether `url` is the icon route with one key after it, in the shapes the server makes: `file:` and a plain file name (ASCII
   letters, digits, `.`, `_` and `-`, not starting with a dot, as `plain_file_name` in registry/persona/custom.rs has it), or
   `builtin:` and a number. A name with `..` inside it is a name; a separator, a query or a name that starts with a dot is not. */
function personaIconUrlOk(url) {
  if (!url.startsWith(PERSONA_ICON_PREFIX)) return false;
  return /^(file:[A-Za-z0-9_-][A-Za-z0-9._-]{0,99}|builtin:[0-9]{1,3})$/.test(url.slice(PERSONA_ICON_PREFIX.length));
}

/* The icon, or '' for one this page does not know how to draw. `token` is the board's, which an image request cannot send as a header.
   `size` is the width and height in px; the stylesheet gives the small one, and a larger form overrides it by its own rule. */
function personaIconHtml(persona, token = '', size = 20) {
  const icon = persona?.icon;
  if (!icon || typeof icon !== 'object') return '';
  if (typeof icon.url === 'string') {
    if (!personaIconUrlOk(icon.url)) return '';
    const src = icon.url + (token ? `?token=${encodeURIComponent(token)}` : '');
    return `<img class="persona-icon" src="${esc(src)}" alt="" aria-hidden="true" width="${size}" height="${size}" loading="lazy">`;
  }
  const shape = Object.hasOwn(PERSONA_SHAPES, icon.shape) ? PERSONA_SHAPES[icon.shape] : '';
  const color = Object.hasOwn(PERSONA_COLORS, icon.color) ? PERSONA_COLORS[icon.color] : '';
  if (!shape || !color) return '';
  return `<svg class="persona-icon" viewBox="0 0 16 16" width="${size}" height="${size}" aria-hidden="true" focusable="false" fill="${color}" stroke="rgba(0,0,0,.28)" stroke-width="1">${shape}</svg>`;
}

/* The name as text, for an aria-label that wraps the title. '' when there is none. */
const personaName = persona => typeof persona?.name === 'string' ? persona.name.trim() : '';

/* The name with its icon, nothing interactive in it, so it sits inside a button. '' when the session has no persona. */
function personaHtml(persona, token = '') {
  const name = personaName(persona);
  if (!name) return '';
  return `<span class="persona" title="${esc(PERSONA_TIP)}">${personaIconHtml(persona, token)}<span class="persona-name">${esc(name)}</span></span>`;
}

/* ` · name` for the end of an aria-label or a tooltip that already names the session; '' for none. */
const personaTip = persona => personaName(persona) ? `（${personaName(persona)}）` : '';

/* The big form on a 「いまの仕事」 row: the icon in a ring that the row's state colours (the stylesheet, by `state`), the status glyph
   (`badge`, markup the caller made, with its own label) as a badge on its corner, and the name under it as text. The icon is decoration
   and the name is what reads, so the row's button keeps its name. '' for a session with no persona: its row is drawn as it was.
   `crown` puts a crown on the icon's other corner, which marks a hub; it is decoration like the icon. `tag` adds 担当 under the name,
   which marks a worker: it is text the row's name reads out, and the stylesheet shows it only for a row under a hub. */
function personaAvatarHtml(persona, badge, token = '', state = '', crown = false, tag = false) {
  const name = personaName(persona);
  if (!name) return '';
  const crownHtml = crown ? '<span class="wk-ava-crown" aria-hidden="true"><span class="material-symbols-outlined">crown</span></span>' : '';
  const tagHtml = tag ? '<span class="wk-ava-tag">担当</span>' : '';
  return `<span class="wk-ava ${esc(state)}" title="${esc(`${name} — ${PERSONA_TIP}`)}"><span class="wk-ava-ring">${personaIconHtml(persona, token)}${badge}${crownHtml}</span><span class="wk-ava-name">${esc(name)}</span>${tagHtml}</span>`;
}

/* ── 担当者: the persona of a task or a hub, as the detail dialogs show it ──────────────────────────────────────────────────────────────
   While persona mode is on, a dialog says whose session the work is: the icon at a size that reads at a glance, the name, 所属 (the
   repository's GitHub owner) and 部署 (its name), and the character when the person's set gives one. It is adjutant's label for the
   session and not a GitHub assignee, which the tooltip says. The character is cut at three lines by the stylesheet, and a button opens
   and closes the rest; it is hidden until `personaMoreWire` has seen that the text is cut, so a short one has no button.
   The markup uses none of what `taskDetailClean` (task-detail-view.js) strips from a dialog (`data-act`, `data-focus`, `id`, `for`,
   `aria-controls`, ...), for the task detail is made of the panel's renderers passed through it. */

/* The keys of the dialogs whose character is open. The button changes the page where it is and records it here, because a dialog is
   drawn again from the state while it is open (not while the focus is in its body, which the button is): the next draw bakes the
   state in through `open` and does not snap it closed. */
const personaOpenKeys = new Set();

/* The character of `persona` in `map` ({ key: character }), the one of the document the persona came from; '' for none. Only that
   map is read: another document's older copy could still hold a character the person has taken out since. */
function personaCharacterOf(persona, map) {
  const key = persona?.key;
  if (typeof key !== 'string' || !map || !Object.hasOwn(map, key)) return '';
  const text = map[key];
  return typeof text === 'string' && text.trim() ? text : '';
}

/* `acme/widget` is owner `acme` and repository `widget`, split at the first `/`; what is missing is ''. */
function personaRepoParts(nwo) {
  const text = typeof nwo === 'string' ? nwo.trim() : '';
  const at = text.indexOf('/');
  return at < 0 ? { owner: '', repo: text } : { owner: text.slice(0, at), repo: text.slice(at + 1) };
}

/* The block for a dialog, or '' for a session with no persona (the dialog is drawn as it was). `nwo` is the repository's `owner/name`,
   `character` the text of the set's `character`, `token` the board's, `open` whether the character was left open, and `history`
   whether to add a 「担当したタスク」 button for a custom persona (`file:` key). */
function personaAssigneeHtml(persona, { nwo = '', character = '', token = '', open = false, history = false } = {}) {
  const name = personaName(persona);
  if (!name) return '';
  const { owner, repo } = personaRepoParts(nwo);
  const where = [owner ? `<span class="persona-assignee-where"><span class="persona-assignee-key">所属</span> ${esc(owner)}</span>` : '',
    repo ? `<span class="persona-assignee-where"><span class="persona-assignee-key">部署</span> ${esc(repo)}</span>` : ''].join('');
  const key = typeof persona?.key === 'string' ? persona.key : '';
  const historyBtn = history && key.startsWith('file:')
    ? `<button type="button" class="persona-history" data-persona-history="${esc(key)}"><span class="material-symbols-outlined" aria-hidden="true">history</span>担当したタスク</button>`
    : '';
  const text = typeof character === 'string' ? character.trim() : '';
  const more = text
    ? `<p class="persona-character">${esc(text)}</p><button type="button" class="persona-more" data-persona-more aria-expanded="${open ? 'true' : 'false'}"${open ? '' : ' hidden'}>${open ? '閉じる' : 'もっと見る'}</button>`
    : '';
  return `<section class="persona-assignee${text && open ? ' open' : ''}" aria-label="担当者" title="${esc(PERSONA_TIP)}">`
    + '<span class="persona-assignee-heading">担当者</span>'
    + `<div class="persona-assignee-body"><span class="persona-assignee-icon">${personaIconHtml(persona, token, 56)}</span>`
    + `<div class="persona-assignee-text"><p class="persona-assignee-name">${esc(name)}</p>${where ? `<p class="persona-assignee-meta">${where}</p>` : ''}${historyBtn}${more}</div></div>`
    + '</section>';
}

/* Status word for the persona task history list. */
function personaHistoryStatus(status) {
  if (status === 'done') return '完了';
  if (status === 'cancelled') return '取り消し';
  return '進行中';
}

/* Updated-at label for the persona task history list: uses `when` when available on the page,
   otherwise the date part of the timestamp so tests without util.js still produce readable text. */
function personaHistoryTime(stamp) {
  if (typeof stamp !== 'string' || !stamp) return '';
  if (typeof when === 'function') return when(stamp);
  const m = /^(\d{4})(\d{2})(\d{2})T/.exec(stamp);
  return m ? `${m[1]}-${m[2]}-${m[3]}` : stamp.split('T')[0];
}

/* The list of tasks a custom persona worked on, for the dialog opened from 「担当したタスク」.
   When `known(task)` is true the title is a button that opens the task detail; otherwise plain text. */
function personaHistoryHtml(tasks, known) {
  if (!Array.isArray(tasks) || !tasks.length) {
    return '<p class="tp-muted">担当したタスクの記録はまだありません</p>';
  }
  const isKnown = typeof known === 'function' ? known : () => false;
  const items = tasks.map(t => {
    const slug = typeof t?.slug === 'string' ? t.slug : '';
    const id = typeof t?.id === 'string' ? t.id : '';
    const title = typeof t?.title === 'string' && t.title.trim() ? t.title : id;
    const status = personaHistoryStatus(t?.status);
    const time = personaHistoryTime(t?.updatedAt);
    const label = isKnown(t)
      ? `<button type="button" class="persona-history-task" data-persona-history-task="${esc(slug)}/${esc(id)}">${esc(title)}</button>`
      : `<span class="persona-history-title">${esc(title)}</span>`;
    return `<li class="persona-history-item">${label}<span class="persona-history-meta"><span class="persona-history-status">${esc(status)}</span>${time ? `<span class="persona-history-time">${esc(time)}</span>` : ''}</span></li>`;
  }).join('');
  return `<ul class="persona-history-list">${items}</ul>`;
}

/* Shows the button of a block that has something to open: the character is cut (it does not fit in its three lines) or it is open
   already. A block that measures nothing is under a hidden layer and is left as it is; it is measured when it is shown. */
function personaMoreMeasure(box) {
  const text = box.querySelector('.persona-character');
  const button = box.querySelector('[data-persona-more]');
  if (!text || !button) return;
  if (box.classList.contains('open')) { button.hidden = false; return; }
  if (!text.clientHeight) return;
  button.hidden = !(text.scrollHeight > text.clientHeight + 1);
}

/* The texts already watched, so one is never observed twice. A text drawn again by a redraw is a new element and the old one goes
   with its block; the observer holds nothing of it once it is detached. */
const personaWatched = new WeakSet();
let personaResizeObserver = null;

/* Measures each block under `root`, and watches its text for a change of size, which is what the dialog's 広げて表示 button and a window
   of another width cause: the lines the text takes change without the page redrawing. */
function personaMoreWire(root) {
  if (!root?.querySelectorAll) return;
  for (const box of root.querySelectorAll('.persona-assignee')) {
    personaMoreMeasure(box);
    const text = box.querySelector('.persona-character');
    if (!text || personaWatched.has(text) || typeof ResizeObserver !== 'function') continue;
    personaResizeObserver ||= new ResizeObserver(entries => {
      for (const entry of entries) {
        const own = entry.target.closest?.('.persona-assignee');
        if (own) personaMoreMeasure(own);
      }
    });
    personaWatched.add(text);
    personaResizeObserver.observe(text);
  }
}

/* A press on the button: the block opens or closes where it is, and the state is kept under the dialog's key for the next draw.
   True when the event was one. */
function personaMoreClick(e) {
  const button = e.target?.closest?.('[data-persona-more]');
  const box = button?.closest('.persona-assignee');
  if (!box) return false;
  const open = !box.classList.contains('open');
  box.classList.toggle('open', open);
  button.setAttribute('aria-expanded', String(open));
  button.textContent = open ? '閉じる' : 'もっと見る';
  const key = box.closest('.qd-layer')?.dataset.qdKey;
  if (key) { if (open) personaOpenKeys.add(key); else personaOpenKeys.delete(key); }
  personaMoreWire(box.parentElement);
  return true;
}
